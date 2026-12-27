//! Enrollment uses the authenticated Iroh peer identity, never an ID in the request.
use super::*;
use singularity_p2p::enrollment::{JoinTarget, Reply, SELF_JOIN, join_target, normalize};
use std::time::{SystemTime, UNIX_EPOCH};
#[path = "registry.rs"]
mod registry;
use registry::edit;
pub(crate) use registry::{members, migrate};
#[path = "console.rs"]
pub(crate) mod console;
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Registry {
    codes: BTreeMap<String, Ticket>,
    pub members: BTreeMap<String, String>,
    pending: BTreeMap<String, String>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Ticket {
    expires: u64,
    remaining: usize,
    review: bool,
    accepted: Vec<String>,
    #[serde(default)]
    total: usize,
    #[serde(default)]
    created: u64,
    #[serde(default)]
    plain: String,
    #[serde(default)]
    remark: String,
}
fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}
impl Ticket {
    fn active(&self, time: u64) -> bool {
        self.expires > time
    }
}
fn hash(input: &str) -> Result<String> {
    Ok(blake3::hash(normalize(input)?.as_bytes())
        .to_hex()
        .to_string())
}
fn name(id: &str) -> String {
    format!("设备 {}", &id[..8])
}
impl Registry {
    fn redeem(&mut self, key: &str, id: &str, time: u64) -> Result<&'static str> {
        let Some(t) = self.codes.get_mut(key) else {
            return Ok("invalid");
        };
        if !t.active(time) {
            return Ok("invalid");
        }
        if t.accepted.iter().any(|x| x == id) && self.members.contains_key(id) {
            return Ok("joined");
        }
        if self.pending.get(id).is_some_and(|k| k == key) {
            return Ok("pending");
        }
        if t.remaining == 0 || self.pending.contains_key(id) || self.members.contains_key(id) {
            return Ok("invalid");
        }
        if self.members.len() + self.pending.len() + legacy_names()?.len() >= 64 {
            return Ok("full");
        }
        t.remaining -= 1;
        if t.review {
            self.pending.insert(id.into(), key.into());
            Ok("pending")
        } else {
            t.accepted.push(id.into());
            self.members.insert(id.into(), name(id));
            Ok("joined")
        }
    }
}
fn config(id: String) -> Result<Invite> {
    let cfg = Invite {
        station: env::var("SG_PUBLIC_STATION")?,
        station_id: id,
        relay: env::var("SG_RELAY").ok(),
        relay_ca: match env::var_os("SG_RELAY_CA_FILE") {
            Some(path) => Some(fs::read_to_string(path)?),
            None => env::var("SG_RELAY_CA").ok(),
        },
    };
    Invite::parse(&serde_json::to_string(&cfg)?)
}
pub(crate) async fn handle(c: Connection, cfg: Invite) -> Result<()> {
    let id = c.remote_id().to_string();
    let (mut tx, mut rx) = c.accept_bi().await?;
    let raw = rx.read_to_end(64).await?;
    let result = tokio::task::spawn_blocking(move || {
        if raw == SELF_JOIN {
            return registry::register_open(&id);
        }
        let key = hash(std::str::from_utf8(&raw)?)?;
        edit(|db, time| db.redeem(&key, &id, time))
    })
    .await??;
    let reply = match result {
        "required" => Reply::InviteRequired,
        "joined" => Reply::Joined(cfg),
        "pending" => Reply::Pending,
        "full" => Reply::Full,
        _ => Reply::Invalid,
    };
    tx.write_all(&serde_json::to_vec(&reply)?).await?;
    tx.finish()?;
    let _ = tx.stopped().await;
    Ok(())
}
pub(crate) async fn setup(id: String) -> Result<Option<Invite>> {
    if env::var_os("SG_PUBLIC_STATION").is_none() {
        return Ok(None);
    }
    let cfg = config(id.clone())?;
    if let Ok(port) = env::var("SG_RELAY_AUTH_PORT") {
        let socket = tokio::net::TcpListener::bind(("127.0.0.1", port.parse::<u16>()?)).await?;
        let app = Router::new().route(
            "/relay-auth",
            axum::routing::post(move |headers: axum::http::HeaderMap| async move {
                let key = headers
                    .get("x-iroh-endpoint-id")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if key == id || member_names().is_ok_and(|m| m.contains_key(key)) {
                    "true"
                } else {
                    "false"
                }
            }),
        );
        tokio::spawn(async move {
            if let Err(e) = axum::serve(socket, app).await {
                eprintln!("relay auth stopped: {e}")
            }
        });
    }
    Ok(Some(cfg))
}
pub(crate) async fn cli(cmd: &str) -> Result<()> {
    let args: Vec<_> = env::args().skip(2).collect();
    if cmd == "join" || cmd == "probe" {
        let target = match (env::var("SG_JOIN_HOST"), env::var_os("SG_JOIN_ID")) {
            (Ok(input), None) => {
                let info = JoinTarget::discover(&input).await?;
                ensure!(
                    info.target.changed_pin()?.is_none(),
                    "station key changed, verify with the administrator"
                );
                info.target
            }
            _ => join_target()?,
        };
        if cmd == "probe" {
            target.probe().await?;
            println!(
                "connected {} require_invite={}",
                target.host(),
                target.policy().await?
            );
            return Ok(());
        }
        ensure!(!file("settings.json").exists(), "already configured");
        let raw = load_key()?.to_bytes();
        let reply = match args.as_slice() {
            [opt] if opt == "--open" => target.join_open(raw).await?,
            [] => {
                let mut code = String::new();
                std::io::stdin().read_line(&mut code)?;
                target.exchange(raw, &code).await?
            }
            _ => anyhow::bail!("join [--open]"),
        };
        match reply {
            Reply::InviteRequired => anyhow::bail!("invite required"),
            Reply::Joined(cfg) => {
                target.remember()?;
                cfg.save_new()?;
                println!("joined {}", cfg.station);
            }
            Reply::Pending => println!("pending"),
            Reply::Invalid => anyhow::bail!("invalid, expired or exhausted"),
            Reply::Full => anyhow::bail!("station full"),
        }
        return Ok(());
    }
    migrate()?;
    if cmd == "require-invite" {
        match args.as_slice() {
            [] => {}
            [value] if value == "on" || value == "off" => {
                registry::set_requires_invite(value == "on")?
            }
            _ => anyhow::bail!("require-invite [on|off]"),
        }
        println!(
            "{}",
            if registry::requires_invite()? {
                "on"
            } else {
                "off"
            }
        );
        return Ok(());
    }
    if cmd == "passwd" {
        return console::set_password(args.first().context("username required")?);
    }
    edit(|db, time| manage(db, time, cmd, &args, "")).map(|out| println!("{out}"))
}
fn manage(
    db: &mut Registry,
    time: u64,
    cmd: &str,
    args: &[String],
    remark: &str,
) -> Result<String> {
    let out = match cmd {
        "invite" => {
            let minutes = args.first().map_or(Ok(60), |s| s.parse::<u64>())?;
            let count = args.get(1).map_or(Ok(1), |s| s.parse::<usize>())?;
            ensure!(
                (1..=43200).contains(&minutes)
                    && (1..=64).contains(&count)
                    && args.len() <= 3
                    && args.get(2).is_none_or(|s| s == "review"),
                "invite [minutes 1..43200] [uses 1..64] [review]"
            );
            ensure!(
                db.codes.values().filter(|t| t.active(time)).count() < 512,
                "too many live invites"
            );
            let mut code = "SG".to_owned();
            for [a, b] in generate_secret()[..10].as_chunks::<2>().0 {
                code.push_str(&format!("-{a:02X}{b:02X}"));
            }
            db.codes.insert(
                hash(&code)?,
                Ticket {
                    expires: time + minutes * 60,
                    remaining: count,
                    review: args.len() == 3,
                    accepted: vec![],
                    created: time,
                    total: count,
                    remark: remark.to_owned(),
                    plain: code.clone(),
                },
            );
            code
        }
        "invites" => db
            .codes
            .iter()
            .filter(|(_, t)| t.active(time) && !t.plain.is_empty())
            .map(|(k, t)| {
                format!(
                    "{k} expires_in={}s remaining={} review={}",
                    t.expires - time,
                    t.remaining,
                    t.review
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        "pending" => db
            .pending
            .iter()
            .map(|(id, k)| format!("{id} {k}"))
            .collect::<Vec<_>>()
            .join("\n"),
        "enrolled" => db
            .members
            .iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join("\n"),
        "approve" | "reject" | "remove" | "revoke" => {
            let id = args
                .first()
                .context("full device ID or invite digest required")?;
            match cmd {
                "revoke" => {
                    db.codes.remove(id).context("unknown invite digest")?;
                    db.pending.retain(|_, v| v != id);
                }
                "remove" => {
                    db.members.remove(id).context("unknown member")?;
                    for t in db.codes.values_mut() {
                        t.accepted.retain(|v| v != id);
                    }
                }
                _ => {
                    let k = db.pending.remove(id).context("no pending application")?;
                    if cmd == "approve" {
                        ensure!(legacy_names()?.len() + db.members.len() < 64);
                        db.codes
                            .get_mut(&k)
                            .context("expired")?
                            .accepted
                            .push(id.clone());
                        db.members.insert(id.clone(), name(id));
                    }
                }
            }
            "ok".into()
        }
        _ => anyhow::bail!("unknown enrollment command"),
    };
    Ok(out)
}
// Only the authenticated connection's identity can be supplied by register().
pub(crate) fn leave(id: &str) -> Result<()> {
    ensure!(!legacy_names()?.contains_key(id), "managed static device");
    edit(|db, time| {
        if db.members.contains_key(id) {
            manage(db, time, "remove", &[id.to_owned()], "")?;
        }
        Ok(())
    })
}
pub(crate) fn cleanup() {
    if let Err(e) = edit(|_, _| Ok(())) {
        eprintln!("invite cleanup failed: {e}");
    }
}
