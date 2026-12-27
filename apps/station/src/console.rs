use super::*;
use argon2::{
    Argon2, PasswordHasher, PasswordVerifier,
    password_hash::{PasswordHash, SaltString},
};
use askama::Template;
use axum::{
    Form,
    http::HeaderMap,
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response as Web},
    routing::{get, post},
};
use rusqlite::{OptionalExtension, params};
use singularity_p2p::discovery::{self, StationInfo};
fn token() -> String {
    blake3::hash(&generate_secret()).to_hex().to_string()
}
pub(super) fn set_password(username: &str) -> Result<()> {
    ensure!(
        (3..=48).contains(&username.len())
            && username
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        "invalid username"
    );
    let mut input = String::new();
    std::io::stdin().read_line(&mut input)?;
    let password = input.trim_end_matches(['\r', '\n']);
    ensure!(
        (16..=256).contains(&password.len()) && !password.trim().is_empty(),
        "password must be 16-256 bytes"
    );
    let salt =
        SaltString::encode_b64(&generate_secret()[..16]).map_err(|_| anyhow::anyhow!("salt"))?;
    let hash = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|_| anyhow::anyhow!("hash"))?
        .to_string();
    registry::open()?.execute(
        "INSERT OR REPLACE INTO console_admin VALUES(1,?,?,?)",
        params![username, hash, token()],
    )?;
    Ok(())
}
fn verify(f: &Credentials) -> Result<Option<String>> {
    let row: Option<(String, String, String)> = registry::open()?
        .query_row(
            "SELECT username,hash,generation FROM console_admin WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((user, hash, generation)) = row else {
        return Ok(None);
    };
    let parsed = PasswordHash::new(&hash).map_err(|_| anyhow::anyhow!("hash"))?;
    Ok((Argon2::default()
        .verify_password(f.password.as_bytes(), &parsed)
        .is_ok()
        && f.username == user)
        .then_some(generation))
}
type Sessions = Arc<Mutex<BTreeMap<String, (Instant, String)>>>;
#[derive(Clone)]
struct Console {
    live: Live,
    sessions: Sessions,
    secure: bool,
    discovery: Option<(u16, String)>,
    entry: String,
    attempts: Arc<Mutex<Vec<Instant>>>,
}
impl Console {
    fn user(&self, h: &HeaderMap) -> Option<String> {
        let cookie = h
            .get("cookie")?
            .to_str()
            .ok()?
            .split(';')
            .find_map(|p| p.trim().strip_prefix("sg_console="))?;
        let generation: String = registry::open()
            .ok()?
            .query_row("SELECT generation FROM console_admin WHERE id=1", [], |r| {
                r.get(0)
            })
            .ok()?;
        let mut sessions = self.sessions.lock().unwrap();
        sessions.retain(|_, (t, g)| t.elapsed().as_secs() < 3600 && *g == generation);
        sessions.contains_key(cookie).then(|| cookie.to_owned())
    }
}
#[derive(Template)]
#[template(path = "login.html")]
struct Login {
    error: bool,
}
#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
}
fn html(t: &impl Template) -> Web {
    match t.render() {
        Ok(s) => Html(s).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn login(State(s): State<Console>, Form(f): Form<Credentials>) -> Web {
    {
        let mut tries = s.attempts.lock().unwrap();
        tries.retain(|t| t.elapsed().as_secs() < 60);
        if tries.len() >= 10 {
            return (StatusCode::TOO_MANY_REQUESTS, "请一分钟后重试").into_response();
        }
        tries.push(Instant::now());
    }
    let Ok(Ok(Some(generation))) = tokio::task::spawn_blocking(move || verify(&f)).await else {
        return (StatusCode::UNAUTHORIZED, html(&Login { error: true })).into_response();
    };
    let secure = if s.secure { "; Secure" } else { "" };
    let id = token();
    s.sessions
        .lock()
        .unwrap()
        .insert(id.clone(), (Instant::now(), generation));
    (
        [(
            "set-cookie",
            format!("sg_console={id}; Path=/; HttpOnly; SameSite=Strict; Max-Age=3600{secure}"),
        )],
        Redirect::to("/"),
    )
        .into_response()
}
fn expired() -> Web {
    ([("hx-redirect", "/login")], Redirect::to("/login")).into_response()
}
async fn logout(State(s): State<Console>, h: HeaderMap) -> Web {
    if let Some(id) = s.user(&h) {
        s.sessions.lock().unwrap().remove(&id);
    }
    (
        [(
            "set-cookie",
            if s.secure {
                "sg_console=; Path=/; HttpOnly; SameSite=Strict; Secure; Max-Age=0"
            } else {
                "sg_console=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0"
            },
        )],
        Redirect::to("/login"),
    )
        .into_response()
}
struct Code {
    key: String,
    plain: String,
    remaining: usize,
    total: usize,
    remark: String,
    review: bool,
    minutes: u64,
    created: u64,
}
struct Member {
    id: String,
    name: String,
    online: bool,
    legacy: bool,
}
struct Application {
    id: String,
    label: String,
    key: String,
}
#[derive(Template)]
#[template(path = "panel.html")]
struct Panel {
    version: &'static str,
    section: String,
    station: String,
    entry: String,
    require_invite: bool,

    codes: Vec<Code>,
    members: Vec<Member>,
    pending: Vec<Application>,
    online: usize,
    active: usize,
    message: String,
}
#[derive(Template)]
#[template(path = "index.html")]
struct Page {
    panel: Panel,
}
fn panel(s: &Console, section: String, message: String) -> Result<Panel> {
    let (mut db, time) = edit(|db, time| Ok((db.clone(), time)))?;
    let mut pending = vec![];
    for (id, key) in db.pending {
        if let Some(t) = db.codes.get(&key) {
            pending.push(Application {
                id,
                label: format!(
                    "{} · {}",
                    t.remark,
                    if t.plain.is_empty() {
                        "旧版申请"
                    } else {
                        &t.plain
                    }
                ),
                key,
            })
        }
    }
    let mut codes: Vec<_> = db
        .codes
        .into_iter()
        .filter(|(_, t)| t.active(time) && !t.plain.is_empty())
        .map(|(key, t)| Code {
            key,
            plain: t.plain,
            remaining: t.remaining,
            total: t.total,
            remark: t.remark,
            review: t.review,
            minutes: (t.expires - time).div_ceil(60),
            created: t.created,
        })
        .collect();
    codes.sort_by_key(|c| std::cmp::Reverse(c.created));
    let legacy = legacy_names()?;
    db.members.extend(legacy.clone());
    let require_invite = registry::requires_invite()?;
    let live = s.live.lock().unwrap();
    let mut members: Vec<_> = db
        .members
        .into_iter()
        .map(|(id, name)| Member {
            online: live.get(&id).is_some_and(|(t, _)| t.elapsed() < TTL),
            legacy: legacy.contains_key(&id),
            id,
            name,
        })
        .collect();
    members.sort_by_key(|m| !m.online);
    let online = members.iter().filter(|m| m.online).count();
    let active = codes.iter().filter(|c| c.remaining > 0).count();
    Ok(Panel {
        version: env!("CARGO_PKG_VERSION"),
        section,
        station: env::var("SG_PUBLIC_STATION").unwrap_or_default(),
        entry: if s.discovery.is_some() {
            s.entry.clone()
        } else {
            String::new()
        },
        require_invite,

        members,
        codes,
        pending,
        online,
        active,
        message,
    })
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Fields {
    section: String,
    op: String,
    require_invite: String,
    id: String,
    minutes: String,
    uses: String,
    count: usize,
    remark: String,
    review: Option<String>,
    key: String,
}
fn change(f: &Fields) -> Result<String> {
    if f.op == "invitation-policy" {
        let required = match f.require_invite.as_str() {
            "on" => true,
            "off" => false,
            _ => anyhow::bail!("invalid invitation policy"),
        };
        registry::set_requires_invite(required)?;
        return Ok(if required {
            "已要求新设备使用邀请码加入。已有成员不受影响。"
        } else {
            "已允许自行加入。请留意新增设备，模型访问仍需单独授权。"
        }
        .into());
    }
    edit(|db, time| {
        if f.op == "issue" {
            ensure!((1..=20).contains(&f.count) && f.remark.chars().count() <= 48);
            let mut args = vec![f.minutes.clone(), f.uses.clone()];
            if f.review.is_some() {
                args.push("review".into())
            }
            for _ in 0..f.count {
                manage(db, time, "invite", &args, f.remark.trim())?;
            }
            return Ok(format!("已签发 {} 枚邀请码", f.count));
        }
        let notice = match f.op.as_str() {
            "approve" | "reject" => {
                ensure!(db.pending.get(&f.id) == Some(&f.key));
                if f.op == "approve" {
                    "已批准，请设备使用原码完成加入"
                } else {
                    "已拒绝申请"
                }
            }
            "remove" => {
                ensure!(!legacy_names()?.contains_key(&f.id));
                "已移除设备"
            }
            "revoke" => "已撤销邀请码",
            _ => anyhow::bail!("invalid operation"),
        };
        manage(db, time, &f.op, std::slice::from_ref(&f.id), "")?;
        Ok(notice.to_string())
    })
}
async fn view(
    State(s): State<Console>,
    h: HeaderMap,
    axum::extract::Query(f): axum::extract::Query<Fields>,
) -> Web {
    render(s, h, f, false).await
}
async fn submit(State(s): State<Console>, h: HeaderMap, Form(f): Form<Fields>) -> Web {
    render(s, h, f, true).await
}
async fn render(s: Console, h: HeaderMap, f: Fields, post: bool) -> Web {
    if s.user(&h).is_none() {
        return expired();
    }
    let partial = h.contains_key("hx-request");
    let result = tokio::task::spawn_blocking(move || {
        let message = if post {
            change(&f).unwrap_or_else(|_| "未完成，请检查参数或刷新列表后重试".into())
        } else {
            String::new()
        };
        let section = match f.section.as_str() {
            "codes" | "members" | "pending" => f.section,
            _ => "home".into(),
        };
        panel(&s, section, message)
    })
    .await;
    match result {
        Ok(Ok(panel)) if partial => html(&panel),
        Ok(Ok(panel)) => html(&Page { panel }),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
// Never serve a key on the plain local console, or if policy storage fails.
async fn discover(State(s): State<Console>) -> Web {
    let Some((udp_port, id)) = s.discovery else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(Ok(required)) = tokio::task::spawn_blocking(registry::requires_invite).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    axum::Json(StationInfo {
        udp_port,
        require_invite: required,
        station_id: id,
    })
    .into_response()
}

pub(crate) async fn start(live: Live, config: Option<&Invite>) -> Result<()> {
    let Ok(port) = env::var("SG_CONSOLE_PORT") else {
        return Ok(());
    };
    let socket = tokio::net::TcpListener::bind(("127.0.0.1", port.parse::<u16>()?)).await?;
    let addr = socket.local_addr()?.to_string();
    let public = env::var("SG_CONSOLE_HTTPS_HOST").ok();
    let discovery = match (public.as_deref(), config) {
        (Some(host), Some(cfg)) => {
            let entry = discovery::public_entry(host)?;
            let (udp_host, port) = cfg.station.rsplit_once(':').context("station address")?;
            if entry
                .host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case(udp_host))
            {
                Some((port.parse::<u16>()?, cfg.station_id.clone()))
            } else {
                None
            }
        }
        _ => None,
    };
    let secure = public.is_some();
    let addr = public.unwrap_or(addr);
    let state = Console {
        secure,
        discovery,
        entry: if secure {
            format!("https://{addr}")
        } else {
            String::new()
        },
        live,
        sessions: Default::default(),
        attempts: Default::default(),
    };
    let scheme = if secure { "https" } else { "http" };
    let origin = format!("{scheme}://{addr}");
    let guard = middleware::from_fn(move |req: Request<Body>, next: Next| {
        let h = req.headers();
        let valid = h.get("host").and_then(|v| v.to_str().ok()) == Some(addr.as_str())
            && (req.method() != "POST"
                || h.get("origin").and_then(|v| v.to_str().ok()) == Some(origin.as_str()));
        async move {
            if !valid {
                return StatusCode::FORBIDDEN.into_response();
            }
            let mut response = next.run(req).await;
            let headers = response.headers_mut();
            headers.insert("cache-control", "no-store".parse().unwrap());
            headers.insert(
                "content-security-policy",
                "default-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'; object-src 'none'".parse().unwrap(),
            );
            headers.insert("x-content-type-options", "nosniff".parse().unwrap());
            response
        }
    });
    let app = Router::new()
        .route("/", get(view).post(submit))
        .route(discovery::PATH, get(discover))
        .route(
            "/login",
            get(|| async { html(&Login { error: false }) }).post(login),
        )
        .route("/logout", post(logout))
        .route(
            "/console.css",
            get(|| async {
                (
                    [("content-type", "text/css")],
                    include_str!("../static/console.css"),
                )
            }),
        )
        .route(
            "/htmx.js",
            get(|| async {
                (
                    [("content-type", "text/javascript")],
                    include_str!("../static/htmx.min.js"),
                )
            }),
        )
        .route(
            "/console.js",
            get(|| async {
                (
                    [("content-type", "text/javascript")],
                    include_str!("../static/console.js"),
                )
            }),
        )
        .route(
            "/logo.png",
            get(|| async { ([("content-type", "image/png")], LOGO_PNG) }),
        )
        .layer(axum::extract::DefaultBodyLimit::max(4096))
        .layer(guard)
        .with_state(state);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(socket, app).await {
            eprintln!("console failed: {e}")
        }
    });
    Ok(())
}
