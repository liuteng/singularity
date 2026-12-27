//! OpenAI and Claude protocol translation over a persistent Codex App Server.
mod models;
mod openai;
mod output;
mod parallel;
mod request;
mod rpc;
use anyhow::{Context, Result, bail, ensure};
use axum::{
    body::{Body, Bytes},
    http::Response,
};
pub use models::{
    MODEL_CONFIG_FILE, ModelConfig, ROUTES as model_routes, available as local_models,
};
use output::Output;
use request::RequestData;
use rpc::Server;
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use tokio::time::timeout;
#[derive(Serialize, Deserialize)]
pub struct Call {
    pub path: String,
    pub post: bool,
    #[serde(default)]
    pub client_scope: Option<String>,
    pub session: Option<String>,
    pub json: String,
}
impl Call {
    pub fn request_body(&self) -> Result<V, &'static str> {
        let Ok(body @ V::Object(_)) = serde_json::from_str::<V>(&self.json) else {
            return Err("Invalid JSON");
        };
        if !body["model"].as_str().is_some_and(models::explicit_model) {
            return Err("A specific model ID is required. Choose an ID from /v1/models.");
        }
        Ok(body)
    }
}

pub fn reply(code: u16, sse: bool, b: Body) -> Http {
    Response::builder()
        .status(code)
        .header("cache-control", "no-store")
        .header(
            "content-type",
            if sse {
                "text/event-stream"
            } else {
                "application/json"
            },
        )
        .body(b)
        .unwrap()
}

type Http = Response<Body>;
type Chunk = std::io::Result<Bytes>;
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Claude,
    Chat,
    Responses,
}
fn id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("system random source");
    blake3::hash(&bytes).to_hex()[..32].to_owned()
}
fn digest(v: &V) -> String {
    blake3::hash(&serde_json::to_vec(v).unwrap())
        .to_hex()
        .to_string()
}
fn ok(value: V) -> Http {
    reply(200, false, Body::from(value.to_string()))
}
fn failure(code: u16, msg: &str) -> Http {
    let kind = match code {
        400 => "invalid_request_error",
        404 => "not_found_error",
        _ => "api_error",
    };
    reply(
        code,
        false,
        Body::from(json!({"type":"error","error":{"type":kind,"message":msg}}).to_string()),
    )
}
struct Entry {
    owner: String,
    pending: Vec<V>,
    root: String,
    head: String,
    thread: String,
    response: String,
    at: Instant,
}
#[derive(Default)]
struct Pool {
    server: Option<Arc<Server>>,
    cli: Option<PathBuf>,
    account: String,
}
impl Pool {
    async fn start(&mut self) -> Result<Server> {
        self.cli = None;
        let paths = tokio::task::spawn_blocking(singularity_platform::codex_candidates).await?;
        self.cli = paths.first().cloned();
        ensure!(self.cli.is_some(), "未安装 Codex");
        // Reserve time for another installation if a stale CLI accepts stdin but never replies.
        let limit = Duration::from_secs(if paths.len() > 1 { 10 } else { 30 });
        for path in paths {
            if let Ok(Ok(server)) = timeout(limit, Server::start(&path)).await {
                self.cli = Some(path);
                return Ok(server);
            }
        }
        bail!("App Server 启动失败")
    }
}
#[derive(Clone, Default)]
pub struct Bridge {
    pool: Arc<AsyncMutex<Pool>>,
    cache: Arc<Mutex<Vec<Entry>>>,
}
fn extend(mut hash: String, items: &[V]) -> String {
    for m in items {
        hash = digest(&json!([hash, m]));
    }
    hash
}
impl Bridge {
    async fn ready(&self) -> Result<Arc<Server>> {
        let mut pool = self.pool.lock().await;
        if pool.server.as_ref().is_none_or(|s| s.closed()) {
            pool.server = None;
            let server = timeout(Duration::from_secs(30), pool.start()).await??;
            pool.server = Some(Arc::new(server));
            pool.account.clear();
            self.cache.lock().unwrap().clear();
        }
        let app = pool.server.as_ref().unwrap().clone();
        let account = app.account().await?;
        if !pool.account.is_empty() && pool.account != account {
            pool.server = None;
            self.cache.lock().unwrap().clear();
            bail!("账号已变更，请重新检测")
        }
        pool.account = account;
        Ok(app)
    }
    pub async fn cli_path(&self) -> Option<PathBuf> {
        self.pool.lock().await.cli.clone()
    }
    pub async fn status(&self) -> String {
        match self.ready().await {
            Ok(_) => "已登录".into(),
            Err(e) => match e.to_string().as_str() {
                "未安装 Codex" => "未安装 Codex",
                "需要登录" => "需要登录",
                _ => "启动失败",
            }
            .into(),
        }
    }
    pub async fn handle(&self, caller: &str, call: Call) -> Http {
        let claude = !call.path.starts_with("/openai/");
        let list = models::available();
        let Ok(config) = ModelConfig::load() else {
            return failure(
                503,
                "Invalid model-mappings.json on provider. Check model settings.",
            );
        };
        if !call.post {
            return models::catalog(&config, &call.path, &list, claude);
        }
        let body = match call.request_body() {
            Ok(body) => body,
            Err(message) => return failure(400, message),
        };
        let Some(model) = body["model"]
            .as_str()
            .and_then(|name| config.resolve(&list, name, claude))
        else {
            return failure(400, "Unknown model. See /v1/models");
        };
        let path = call.path.split('?').next().unwrap_or_default();
        let kind = if claude {
            Kind::Claude
        } else if path.ends_with("/responses") {
            Kind::Responses
        } else {
            Kind::Chat
        };
        if body["store"] == true
            || body["n"].as_u64().is_some_and(|n| n != 1)
            || body.get("stream").is_some_and(|v| !v.is_boolean())
        {
            return failure(400, "Unsupported generation settings");
        }
        let mut req = match RequestData::new(body, &call, caller, kind, model.into()) {
            Ok(r) => r,
            Err(e) => return failure(400, &e.to_string()),
        };
        if path.ends_with("/count_tokens") {
            return ok(json!({"input_tokens":req.estimate}));
        }
        let Ok(app) = self.ready().await else {
            return failure(503, "Codex unavailable. Check CLI and ChatGPT login.");
        };
        if std::env::var_os("SG_TOOL_DIAGNOSTICS").is_some() {
            eprintln!(
                "{kind:?} parallel={} tools={}",
                req.parallel,
                req.tools.len()
            );
        }
        let root = digest(&json!([app.generation, req.root]));

        let last = req.start;
        let prefix = extend(root.clone(), &req.history[..last]);
        let entry = {
            let mut cache = self.cache.lock().unwrap();
            cache.retain(|e| {
                let keep = e.at.elapsed() < Duration::from_secs(1800);
                if !keep {
                    app.release(&e.thread)
                }
                keep
            });
            let position = cache.iter().rposition(|e| match &req.previous {
                Some(previous) => e.owner == req.owner && &e.response == previous,
                None => {
                    e.root == root
                        && req.history[last]["role"] == "user"
                        && ((last == 0 && req.session) || (last > 0 && e.head == prefix))
                }
            });
            if let Some(i) = position.filter(|_| req.previous.is_some()) {
                req.bindings = match openai::continuation(&cache[i].pending, &req.history) {
                    Ok(v) => v,
                    Err(e) => return failure(400, &e.to_string()),
                };
                req.start = 0;
            }
            position.map(|i| cache.remove(i))
        };
        if entry.is_none() && req.previous.is_some() {
            return failure(404, "Unknown previous_response_id");
        }
        parallel::record_results(&req);
        let reused = entry.is_some();
        let cache = self.cache.clone();
        let (tx, mut rx) = mpsc::channel::<Chunk>(512);
        let streaming = req.stream;
        tokio::spawn(async move {
            let mut out = Output::new(&req, tx.clone());
            let work = async {
                let (thread, start, head) = match entry {
                    Some(e) => (
                        e.thread,
                        if req.previous.is_none() { last } else { 0 },
                        e.head,
                    ),
                    None => (app.thread(&req.model).await?, 0, root.clone()),
                };
                struct Lease<'a>(&'a Server, Option<String>);
                impl Drop for Lease<'_> {
                    fn drop(&mut self) {
                        if let Some(t) = &self.1 {
                            self.0.release(t)
                        }
                    }
                }
                let mut lease = Lease(&app, Some(thread.clone()));
                ensure!(!tx.is_closed());
                out.begin()?;
                let (raw, usage) = app
                    .turn(&thread, req.params(start), |d| out.delta(d), &tx)
                    .await?;
                let assistant = out.finish(raw, usage)?;
                let pending = openai::pending(&assistant);
                parallel::trace(req.kind, "sent", pending.len(), 0);
                let head = extend(extend(head, &req.history[start..]), &[assistant]);
                let mut c = cache.lock().unwrap();
                if c.len() >= 64 {
                    app.release(&c.remove(0).thread);
                }
                c.push(Entry {
                    owner: req.owner.clone(),
                    pending,
                    root,
                    head,
                    thread,
                    response: out.id.clone(),
                    at: Instant::now(),
                });
                lease.1.take();
                Ok::<(), anyhow::Error>(())
            };
            if !matches!(timeout(Duration::from_secs(180), work).await, Ok(Ok(()))) && streaming {
                let _=tx.send(Ok(Bytes::from_static(b"event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"api_error\",\"message\":\"Codex turn failed\"}}\n\n"))).await;
            }
        });
        let mut response = if streaming {
            let stream = futures_util::stream::unfold(rx, |mut rx| async {
                rx.recv().await.map(|v| (v, rx))
            });
            reply(200, true, Body::from_stream(stream))
        } else {
            match rx.recv().await {
                Some(Ok(bytes)) => reply(200, false, Body::from(bytes)),
                _ => failure(502, "Codex turn failed"),
            }
        };
        response.headers_mut().insert(
            "x-singularity-session",
            if reused { "reused" } else { "new" }.parse().unwrap(),
        );
        response
    }
}
