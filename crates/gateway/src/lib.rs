//! HTTP API and request dispatch to a local Codex process or an authorized peer.
use anyhow::{Context, Result, ensure};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::{Request, Response, StatusCode},
};
use iroh::{
    Endpoint, EndpointAddr, RelayMode, SecretKey,
    endpoint::{Connection, presets},
};
use singularity_bridge as bridge;
use singularity_p2p::{
    INFER, Invite, Membership, MembershipState, Network, Peer, Routes, TTL, endpoint, file,
    generate_secret, pause, relay_tls, select, target, write_state,
};
use std::{
    env, fs,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};
pub mod lan;
mod transport;
use transport::{gateway, provide};
#[derive(Clone)]
struct Node {
    scope_key: [u8; 32],
    native: Option<bridge::Bridge>,
    port: u16,
    cli: bool,
    key: String,
}
pub async fn node(ep: Endpoint) -> Result<()> {
    let key = fs::read_to_string(file("token"))?.trim().to_owned();
    ensure!(key.len() >= 32, "token too short");
    let listener = tokio::net::TcpListener::bind((
        "127.0.0.1",
        env::var("PORT").unwrap_or("8787".into()).parse::<u16>()?,
    ))
    .await?;
    let native = env::var_os("SG_DEMO")
        .is_none()
        .then(bridge::Bridge::default);
    if let Some(app) = native.clone() {
        tokio::spawn(async move {
            eprintln!("Codex {}", app.status().await);
        });
    }
    let node = Node {
        scope_key: generate_secret(),
        native,
        port: listener.local_addr()?.port(),
        cli: true,
        key,
    };
    let session = Session::default();
    session.restore(&node, ep, Routes::default())?;
    serve(listener, node, session).await
}

#[derive(Clone, Default)]
pub struct RecentRequests(Arc<Mutex<std::collections::VecDeque<String>>>);
impl RecentRequests {
    pub fn snapshot(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().cloned().collect()
    }
}
#[derive(Default, Clone)]
struct Session {
    recent: RecentRequests,
    joined: Arc<Mutex<Option<Network>>>,
    membership: MembershipState,
}
pub struct Desktop {
    session: Session,
    node: Node,
    pub recent: RecentRequests,
    pub routes: Routes,
    pub gateway: tokio::task::JoinHandle<Result<()>>,
}

// Local HTTP and Codex do not require a device identity, UDP or a relay.
pub fn desktop(
    native: Option<bridge::Bridge>,
    listener: tokio::net::TcpListener,
) -> Result<Desktop> {
    let session = Session::default();
    let node = Node {
        scope_key: generate_secret(),
        native,
        port: listener.local_addr()?.port(),
        cli: false,
        key: String::new(),
    };
    let gateway = tokio::spawn(serve(listener, node.clone(), session.clone()));
    Ok(Desktop {
        recent: session.recent.clone(),
        session,
        node,
        gateway,
        routes: Routes::default(),
    })
}

impl Desktop {
    pub async fn restore(&self, identity: [u8; 32]) -> Result<()> {
        let ep = endpoint(SecretKey::from_bytes(&identity), false).await?;
        self.session.restore(&self.node, ep, self.routes.clone())
    }

    pub fn membership(&self) -> Membership {
        *self.session.membership.lock().unwrap()
    }
    pub fn leave(&self) -> Result<()> {
        let id = self
            .session
            .joined
            .lock()
            .unwrap()
            .as_ref()
            .context("not connected")?
            .ep
            .id()
            .to_string();
        let mut state = self.session.membership.lock().unwrap();
        ensure!(*state == Membership::Active);
        pause()?;
        select("local", "")?;
        write_state("leave.pending", id.as_bytes())?;
        *state = Membership::Leaving;
        Ok(())
    }
    pub fn detach(&self) -> Result<()> {
        ensure!(matches!(
            self.membership(),
            Membership::Removed | Membership::Left
        ));
        self.session.joined.lock().unwrap().take();
        self.clear_station()
    }
    // Also used when a newly generated identity has no previous membership.
    pub fn clear_station(&self) -> Result<()> {
        ensure!(self.session.joined.lock().unwrap().is_none());
        pause()?;
        select("local", "")?;
        write_state("online.json", b"{}")?;
        let mut settings: serde_json::Value =
            serde_json::from_slice(&fs::read(file("settings.json"))?)?;
        let map = settings.as_object_mut().context("settings")?;
        for key in ["station", "station_id", "relay", "relay_ca"] {
            map.remove(key);
        }
        write_state("settings.json", &serde_json::to_vec_pretty(&settings)?)?;
        let _ = fs::remove_file(file("leave.pending"));
        Ok(())
    }
    pub async fn attach(&self, identity: [u8; 32], cfg: Invite) -> Result<()> {
        ensure!(self.session.joined.lock().unwrap().is_none());
        let relay = cfg
            .relay
            .as_deref()
            .map(str::parse::<iroh::RelayUrl>)
            .transpose()?;
        let mut addr = EndpointAddr::new(cfg.station_id.parse()?);
        let mut builder = Endpoint::builder(presets::Minimal)
            .secret_key(SecretKey::from_bytes(&identity))
            .alpns(vec![INFER.to_vec()]);
        if let Some(url) = relay.clone() {
            addr = addr.with_relay_url(url.clone());
            builder = builder.relay_mode(RelayMode::custom([url]));
            if let Some(ca) = &cfg.relay_ca {
                builder = builder.ca_tls_config(relay_tls(ca)?);
            }
        } else {
            builder = builder.relay_mode(RelayMode::Disabled);
        }
        let network = Network::new(builder.bind().await?, relay, self.routes.clone());
        cfg.save_desktop()?;
        self.session
            .connect(&self.node, network, cfg.station, addr, Membership::Active);
        Ok(())
    }
}

impl Session {
    fn restore(&self, node: &Node, ep: Endpoint, routes: Routes) -> Result<()> {
        let id = if env::var_os("SG_STATION_ID").is_some() {
            env::var("SG_STATION_ID")?.parse()?
        } else {
            fs::read_to_string(file("station.id"))?.trim().parse()?
        };
        let host = env::var("SG_STATION")?;
        let relay = env::var("SG_RELAY")
            .ok()
            .map(|s| s.parse::<iroh::RelayUrl>())
            .transpose()?;
        let mut addr = EndpointAddr::new(id);
        if let Some(url) = &relay {
            addr = addr.with_relay_url(url.clone());
        }
        let status = if !node.cli
            && fs::read_to_string(file("leave.pending")).ok() == Some(ep.id().to_string())
        {
            Membership::Leaving
        } else {
            Membership::Active
        };
        self.connect(node, Network::new(ep, relay, routes), host, addr, status);
        Ok(())
    }

    fn connect(
        &self,
        node: &Node,
        network: Network,
        host: String,
        addr: EndpointAddr,
        status: Membership,
    ) {
        let ep = network.ep.clone();
        *self.membership.lock().unwrap() = status;
        *self.joined.lock().unwrap() = Some(network.clone());
        println!("node {} http://127.0.0.1:{}", ep.id(), node.port);
        network.start_directory(host, addr, self.membership.clone());
        let node = node.clone();
        tokio::spawn(async move {
            while let Some(incoming) = ep.accept().await {
                let node = node.clone();
                let network = network.clone();
                tokio::spawn(async move {
                    if let Ok(c) = incoming.await {
                        let _ = provide(c, node, network).await;
                    }
                });
            }
        });
    }
}

async fn serve(listener: tokio::net::TcpListener, state: Node, session: Session) -> Result<()> {
    let cli = state.cli;
    let recent = session.recent;
    let joined = session.joined;
    let mut router = Router::new().fallback(move |req: Request<Body>| {
        let network = joined.lock().unwrap().clone();
        gateway(State((state.clone(), network)), req)
    });
    if !cli {
        // Retain only fixed operation names and response metadata, never inputs or headers.
        router = router.layer(axum::middleware::from_fn(
            move |req: Request<Body>, next: axum::middleware::Next| {
                let recent = recent.clone();
                async move {
                    let name = match req.uri().path() {
                        "/openai/v1/chat/completions" => Some("Chat Completions"),
                        "/openai/v1/responses" => Some("Responses"),
                        "/claude/v1/messages" => Some("Claude Messages"),
                        "/claude/v1/messages/count_tokens" => Some("Claude Token 估算"),
                        "/openai/v1/models" => Some("OpenAI 模型目录"),
                        "/claude/v1/models" => Some("Claude 模型目录"),
                        _ => None,
                    };
                    let start = Instant::now();
                    let response = next.run(req).await;
                    if let Some(name) = name {
                        let mut rows = recent.0.lock().unwrap();
                        rows.push_front(format!(
                            "{}    ·    HTTP {}    ·    {} ms",
                            name,
                            response.status().as_u16(),
                            start.elapsed().as_millis()
                        ));
                        rows.truncate(30);
                    }
                    response
                }
            },
        ));
    }
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;
    Ok(())
}
