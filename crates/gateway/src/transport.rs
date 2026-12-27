use super::*;
use axum::response::IntoResponse;
use futures_util::{StreamExt, stream};
use std::io;
type Http = Response<Body>;
use singularity_bridge::{Call, reply};
fn valid(path: &str, post: bool) -> bool {
    let p = path.split('?').next().unwrap_or_default();
    let Some((proto, tail)) = p.trim_start_matches('/').split_once('/') else {
        return false;
    };
    let tail = tail
        .strip_prefix("v1/v1/")
        .or_else(|| tail.strip_prefix("v1/"))
        .unwrap_or("");
    if !matches!(proto, "openai" | "claude" | "anthropic")
        || !path.starts_with('/')
        || path.starts_with("//")
        || path.len() > 4096
    {
        return false;
    }
    if !post {
        return tail == "models"
            || tail.strip_prefix("models/").is_some_and(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|x| x.is_ascii_alphanumeric() || b"-_.".contains(&x))
                    && s != "."
                    && s != ".."
            });
    }
    match proto {
        "openai" => matches!(tail, "responses" | "chat/completions"),
        _ => matches!(tail, "messages" | "messages/count_tokens"),
    }
}
fn error(status: StatusCode, msg: &str) -> Http {
    reply(
        status.as_u16(),
        false,
        Body::from(
            serde_json::json!({"type":"error","error":{"type":"gateway_error","message":msg}})
                .to_string(),
        ),
    )
}
async fn local(n: &Node, network: Option<&Network>, caller: &str, call: Call) -> Result<Http> {
    ensure!(valid(&call.path, call.post));
    if let Some(native) = &n.native {
        return Ok(native.handle(caller, call).await);
    }
    let stream = if call.post {
        match call.request_body() {
            Ok(body) => body["stream"] == true,
            Err(message) => return Ok(error(StatusCode::BAD_REQUEST, message)),
        }
    } else {
        false
    };
    let id = network.map_or_else(|| "local".to_string(), |net| net.ep.id().to_string());
    let value = if !call.post {
        let (alias, _, target) = bridge::model_routes[0];
        let model = if call.path.starts_with("/openai/") {
            target
        } else {
            alias
        };
        serde_json::json!({"data":[{"id":model,"node":id}]})
    } else {
        serde_json::json!({"node":id,"path":call.path})
    };
    if stream {
        let chunks = stream::iter([format!("data: {value}\n\n"), "data: [DONE]\n\n".to_owned()])
            .then(|s| async move {
                if s.contains("[DONE]") {
                    sleep(Duration::from_millis(700)).await
                }
                Ok::<_, io::Error>(s)
            });
        return Ok(reply(200, true, Body::from_stream(chunks)));
    }
    Ok(reply(200, false, Body::from(value.to_string())))
}
async fn send_response(tx: &mut iroh::endpoint::SendStream, resp: Http) -> Result<()> {
    let [a, b] = resp.status().as_u16().to_be_bytes();
    tx.write_all(&[
        a,
        b,
        (resp.headers()["content-type"] == "text/event-stream") as u8,
    ])
    .await?;
    let mut stream = resp.into_body().into_data_stream();
    while let Some(chunk) = stream.next().await {
        tx.write_all(&chunk?).await?;
    }
    tx.finish()?;
    Ok(())
}
pub(super) async fn provide(c: Connection, n: Node, network: Network) -> Result<()> {
    let id = c.remote_id().to_string();
    ensure!(network.incoming(&id));
    let slots = Arc::new(tokio::sync::Semaphore::new(8));
    while let Ok((mut tx, mut rx)) = c.accept_bi().await {
        let id = id.clone();
        let n = n.clone();
        let network = network.clone();
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            tx.reset(1u32.into())?;
            continue;
        };
        tokio::spawn(async move {
            let _permit = permit;
            let stopped = tx.stopped();
            let job = async {
                let bytes =
                    timeout(Duration::from_secs(10), rx.read_to_end(2 * 1024 * 1024)).await??;
                let call: Call = serde_json::from_slice(&bytes)?;
                ensure!(network.incoming(&id) && call.json.len() <= 1024 * 1024);
                let resp = local(&n, Some(&network), &id, call).await?;
                send_response(&mut tx, resp).await
            };
            let revoke = async {
                loop {
                    sleep(Duration::from_millis(200)).await;
                    if !network.incoming(&id) {
                        break;
                    }
                }
            };
            let ok = tokio::select! {r=job=>r.is_ok(),_=stopped=>false,_=revoke=>false,_=sleep(Duration::from_secs(200))=>false};
            if !ok {
                let _ = tx.reset(2u32.into());
            }
        });
    }
    Ok(())
}
async fn remote(network: &Network, target: String, peer: Peer, call: Call) -> Result<Http> {
    let c = network
        .routes
        .connect(&network.ep, &target, peer.addr)
        .await?;
    let (mut tx, mut rx) = c.open_bi().await?;
    ensure!(
        network
            .list()
            .get(&target)
            .is_some_and(|p| !p.accepts.is_empty())
    );
    tx.write_all(&serde_json::to_vec(&call)?).await?;
    tx.finish()?;
    let mut h = [0; 3];
    rx.read_exact(&mut h).await?;
    let status = u16::from_be_bytes([h[0], h[1]]);
    ensure!((200..=599).contains(&status));
    let body = stream::try_unfold(rx, |mut rx| async move {
        let mut buf = vec![0; 16384];
        match timeout(Duration::from_secs(190), rx.read(&mut buf))
            .await
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?
        {
            Some(size) => {
                buf.truncate(size);
                Ok::<_, io::Error>(Some((Bytes::from(buf), rx)))
            }
            None => Ok(None),
        }
    });
    Ok(reply(status, h[2] == 1, Body::from_stream(body)))
}
// Normalize only model discovery. Never reinterpret a write or change an explicit protocol.
fn discovery_path(raw: &str, anthropic: bool) -> String {
    let (path, query) = raw.split_at(raw.find('?').unwrap_or(raw.len()));
    let (prefix, rest) = ["/claude/", "/anthropic/", "/openai/"]
        .into_iter()
        .find_map(|prefix| path.strip_prefix(prefix).map(|rest| (prefix, rest)))
        .unwrap_or_else(|| {
            (
                if anthropic || path == "/models" || path.starts_with("/models/") {
                    "/claude/"
                } else {
                    "/openai/"
                },
                path.strip_prefix('/').unwrap_or(path),
            )
        });
    let tail = rest
        .strip_prefix("v1/v1/")
        .or_else(|| rest.strip_prefix("v1/"))
        .unwrap_or(rest);
    if tail == "models" || tail.starts_with("models/") {
        return format!(
            "{prefix}v1/{}{query}",
            tail.strip_suffix('/').unwrap_or(tail)
        );
    }
    raw.to_owned()
}

fn native_or_same_origin(headers: &axum::http::HeaderMap, host: &str) -> bool {
    let mut origins = headers.get_all("origin").iter();
    if let Some(origin) = origins.next()
        && (origins.next().is_some() || origin.as_bytes() != format!("http://{host}").as_bytes())
    {
        return false;
    }
    // Chromium's native networking layer also sends Fetch Metadata.
    headers
        .get_all("sec-fetch-site")
        .iter()
        .all(|v| matches!(v.as_bytes(), b"none" | b"same-origin"))
}

pub(super) async fn gateway(
    State((n, network)): State<(Node, Option<Network>)>,
    req: Request<Body>,
) -> Http {
    let headers = req.headers();

    let path = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or_default()
        .to_owned();
    let post = req.method() == "POST";
    let path = if post {
        path
    } else {
        discovery_path(
            &path,
            headers.contains_key("anthropic-version") || headers.contains_key("x-api-key"),
        )
    };
    if !post && req.method() != "GET" {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let host = headers
        .get("host")
        .and_then(|s| s.to_str().ok())
        .unwrap_or_default();
    let valid_host = host
        .strip_prefix("127.0.0.1:")
        .and_then(|s| s.parse::<u16>().ok())
        .is_some();
    let mut caller = String::from("local");
    if !n.cli {
        let Some(axum::extract::ConnectInfo(std::net::SocketAddr::V4(peer))) =
            req.extensions()
                .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        else {
            return StatusCode::FORBIDDEN.into_response();
        };
        if !lan::permits(*peer.ip(), host, n.port, lan::enabled(), &lan::interfaces()) {
            return error(
                StatusCode::FORBIDDEN,
                "Client address or Host is outside the allowed network",
            );
        }
        if !native_or_same_origin(headers, host) {
            return error(
                StatusCode::FORBIDDEN,
                "Cross-origin browser requests are disabled",
            );
        }
        if !peer.ip().is_loopback() {
            caller = format!("lan-{:08x}", u32::from(*peer.ip()));
        }
    }
    if n.cli
        && let Some(origin) = headers.get("origin")
        && (!valid_host
            || path != "/_station"
            || origin.as_bytes() != format!("http://{host}").as_bytes())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if n.cli && !post && path == "/" && valid_host {
        return Response::builder().status(200).header("content-type","text/html; charset=utf-8").header("content-security-policy","default-src 'none'; connect-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'").body(Body::from(include_str!("panel.html"))).unwrap();
    }
    if !post && path == "/health" {
        return reply(200, false, Body::from(r#"{"status":"ok"}"#));
    }
    let bearer = headers
        .get("authorization")
        .and_then(|s| s.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));
    let api = headers.get("x-api-key").and_then(|s| s.to_str().ok());
    if n.cli && path == "/_station" {
        let Some(network) = network.as_ref() else {
            return error(StatusCode::SERVICE_UNAVAILABLE, "Station unavailable");
        };
        let secret = fs::read_to_string(file("admin")).unwrap_or_default();
        if !valid_host || secret.len() < 32 || bearer != Some(secret.trim()) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        if post {
            let Ok(body) = axum::body::to_bytes(req.into_body(), 128).await else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            let Ok(t) = std::str::from_utf8(&body) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            if t != "local"
                && (t == network.ep.id().to_string()
                    || !network.list().get(t).is_some_and(|p| !p.accepts.is_empty()))
            {
                return StatusCode::FORBIDDEN.into_response();
            }
            if write_state("target", t.as_bytes()).is_err() {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        }
        let peers = network
            .list()
            .into_iter()
            .map(
                |(id, p)| serde_json::json!({"id":id,"name":p.name,"access":!p.accepts.is_empty()}),
            )
            .collect::<Vec<_>>();
        let active = target().unwrap_or_default();
        let status = serde_json::json!({
            "target": active, "path": network.routes.path(&active),
            "nodes": peers, "me": network.ep.id().to_string()
        });
        return reply(200, false, Body::from(status.to_string()));
    }
    if n.cli && (bearer.or(api) != Some(n.key.as_str()) || api.is_some_and(|s| s != n.key)) {
        return error(StatusCode::UNAUTHORIZED, "Invalid local key");
    }
    let Ok(target) = target() else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Target state unavailable");
    };
    if !valid(&path, post) {
        return error(StatusCode::NOT_FOUND, "Unknown endpoint");
    }
    let session = headers
        .get("x-session-id")
        .and_then(|s| s.to_str().ok())
        .map(str::to_owned);
    let limit = if target == "local" { 16 } else { 1 } * 1024 * 1024;
    let Ok(body) = axum::body::to_bytes(req.into_body(), limit).await else {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "Request too large");
    };
    let Ok(json) = String::from_utf8(body.to_vec()) else {
        return error(StatusCode::BAD_REQUEST, "Invalid UTF-8");
    };
    let call = Call {
        // Keep LAN client histories distinct when the selected target is remote.
        client_scope: (caller != "local").then(|| {
            blake3::keyed_hash(&n.scope_key, caller.as_bytes())
                .to_hex()
                .to_string()
        }),
        path,
        post,
        session,
        json,
    };
    let result = if target == "local" {
        local(&n, network.as_ref(), &caller, call).await
    } else {
        // Older providers may silently select a model. Reject implicit requests before forwarding.
        if post && let Err(message) = call.request_body() {
            return error(StatusCode::BAD_REQUEST, message);
        }
        // A saved remote target must never silently fall back to local inference.
        let Some(network) = network.as_ref() else {
            return error(StatusCode::SERVICE_UNAVAILABLE, "Station unavailable");
        };
        // A network change can briefly interrupt the directory before QUIC
        // migrates. Never use a stale grant or retry an inference after dispatch.
        let mut roster = network.list();
        if roster.is_empty() {
            let _ = timeout(TTL, async {
                while roster.is_empty() {
                    sleep(Duration::from_millis(100)).await;
                    roster = network.list();
                }
            })
            .await;
        }
        let Some(p) = roster.remove(&target) else {
            return error(StatusCode::SERVICE_UNAVAILABLE, "Selected node offline");
        };
        if p.accepts.is_empty() {
            return error(
                StatusCode::FORBIDDEN,
                "Selected node has not granted access",
            );
        }
        let Ok(r) = timeout(Duration::from_secs(200), remote(network, target, p, call)).await
        else {
            return error(StatusCode::GATEWAY_TIMEOUT, "Selected node timed out");
        };
        r
    };
    result.unwrap_or_else(|_| {
        error(
            StatusCode::BAD_GATEWAY,
            "Selected node unavailable; no fallback",
        )
    })
}
