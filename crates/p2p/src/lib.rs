//! Shared Iroh protocol, local identity, device discovery and authorization.
use anyhow::{Context, Result, ensure};
use iroh::{
    Endpoint, EndpointAddr, RelayMode, SecretKey,
    endpoint::{Connection, presets},
};
use serde::{Deserialize, Serialize};
use singularity_platform as platform;
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};
pub mod discovery;
pub mod enrollment;
mod invite;
pub use invite::{Invite, relay_tls};
mod routes;
pub use routes::Routes;
pub const DIRECTORY: &[u8] = b"singularity/station/1";
pub const INFER: &[u8] = b"singularity/infer/1";
pub const TTL: Duration = Duration::from_secs(9);
pub type Roster = BTreeMap<String, Peer>;
#[derive(Serialize, Deserialize, Clone)]
pub struct Peer {
    pub addr: EndpointAddr,
    pub name: String,
    pub accepts: Vec<String>,
}
pub fn file(name: &str) -> PathBuf {
    PathBuf::from(env::var_os("SG_DIR").unwrap_or_else(|| ".".into())).join(name)
}
pub fn write_state(name: &str, b: &[u8]) -> Result<()> {
    let tmp = file(&format!(".{name}.{}", std::process::id()));
    fs::write(&tmp, b)?;
    fs::rename(tmp, file(name))?;
    Ok(())
}
pub fn load_key() -> Result<SecretKey> {
    let path = file("identity");
    if !path.exists() {
        let mut f = platform::new_file(&path)?;
        f.write_all(&SecretKey::generate().to_bytes())?;
    }
    Ok(SecretKey::from_bytes(
        &fs::read(&path)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid identity file"))?,
    ))
}
fn allow() -> Vec<String> {
    fs::read_to_string(file("allow"))
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}
pub fn allowed(v: &[String], id: &str) -> bool {
    v.iter().any(|k| k == "*" || k == id)
}
pub async fn endpoint(key: SecretKey, station: bool) -> Result<Endpoint> {
    let mut b = Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .alpns(if station {
            vec![DIRECTORY.to_vec(), enrollment::JOIN.to_vec()]
        } else {
            vec![INFER.to_vec()]
        });
    let mode = match env::var("SG_RELAY") {
        Ok(url) => {
            let loopback_test = cfg!(debug_assertions)
                && env::var_os("SG_LOOPBACK").is_some()
                && url
                    .strip_prefix("http://127.0.0.1:")
                    .and_then(|p| p.trim_end_matches('/').parse::<u16>().ok())
                    .is_some();
            ensure!(
                url.starts_with("https://") || loopback_test,
                "HTTPS relay required"
            );
            RelayMode::custom([url.parse()?])
        }
        Err(_) => RelayMode::Disabled,
    };
    if let Ok(pem) = env::var("SG_RELAY_CA") {
        ensure!(env::var("SG_RELAY")?.starts_with("https://"));
        b = b.ca_tls_config(invite::relay_tls(&pem)?);
    } else if let Some(path) = env::var_os("SG_RELAY_CA_FILE") {
        ensure!(env::var("SG_RELAY")?.starts_with("https://"));
        b = b.ca_tls_config(invite::relay_tls(&fs::read_to_string(path)?)?);
    }
    b = b.relay_mode(mode);
    if !station && env::var_os("SG_RELAY_ONLY").is_some() {
        ensure!(env::var_os("SG_RELAY").is_some(), "relay required");
        b = b.clear_ip_transports();
    } else if station || env::var_os("SG_LOOPBACK").is_some() {
        let bind = if station {
            env::var("SG_BIND").unwrap_or_else(|_| "127.0.0.1:4242".to_owned())
        } else {
            "127.0.0.1:0".to_owned()
        };
        b = b
            .clear_ip_transports()
            .bind_addr(bind.parse::<std::net::SocketAddr>()?)?;
    }
    Ok(b.bind().await?)
}
// Control frames cannot be confused with a JSON peer or a roster.
pub const LEAVE: &[u8] = b"leave/1";
pub const REMOVED: &[u8] = b"removed/1";
pub const LEFT: &[u8] = b"left/1";
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Membership {
    #[default]
    Active,
    Leaving,
    Removed,
    Left,
}
pub type MembershipState = Arc<Mutex<Membership>>;

#[derive(Clone)]
pub struct Network {
    pub ep: Endpoint,
    relay: Option<iroh::RelayUrl>,
    roster: Arc<Mutex<Option<(Instant, Roster)>>>,
    pub routes: Routes,
}
impl Network {
    pub fn new(ep: Endpoint, relay: Option<iroh::RelayUrl>, routes: Routes) -> Self {
        Self {
            ep,
            relay,
            roster: Default::default(),
            routes,
        }
    }
    pub fn list(&self) -> Roster {
        self.roster
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(t, _)| t.elapsed() < TTL)
            .map(|(_, r)| r.clone())
            .unwrap_or_default()
    }
    pub fn incoming(&self, id: &str) -> bool {
        allowed(&allow(), id) && self.list().contains_key(id)
    }
    async fn sync(&self, addr: EndpointAddr, membership: &MembershipState) -> Result<Membership> {
        let c = timeout(TTL, self.ep.connect(addr, DIRECTORY)).await??;
        loop {
            let leaving = *membership.lock().unwrap() == Membership::Leaving;
            let frame = timeout(Duration::from_secs(4), async {
                let (mut tx, mut rx) = c.open_bi().await?;
                let hello = Peer {
                    addr: self.ep.addr(),
                    name: String::new(),
                    accepts: allow(),
                };
                if leaving {
                    tx.write_all(LEAVE).await?;
                } else {
                    tx.write_all(&serde_json::to_vec(&hello)?).await?;
                }
                tx.finish()?;
                Ok::<_, anyhow::Error>(rx.read_to_end(524288).await?)
            })
            .await??;
            if frame == REMOVED {
                return Ok(Membership::Removed);
            }
            if leaving && frame == LEFT {
                return Ok(Membership::Left);
            }
            let mut peers: Roster = serde_json::from_slice(&frame)?;
            ensure!(peers.contains_key(&self.ep.id().to_string()));
            // Never dial a relay supplied solely by another member.
            let relay = self.relay.clone();
            for (id, peer) in &mut peers {
                ensure!(peer.addr.id.to_string() == *id);
                let mut addr = EndpointAddr::new(peer.addr.id);
                for ip in peer.addr.ip_addrs() {
                    addr = addr.with_ip_addr(*ip);
                }
                if let Some(url) = &relay {
                    addr = addr.with_relay_url(url.clone());
                }
                peer.addr = addr;
            }
            self.routes.retain(&peers);
            let summary = peers
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        serde_json::json!({"name":v.name,"access":!v.accepts.is_empty()}),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            write_state("online.json", &serde_json::to_vec_pretty(&summary)?)?;
            *self.roster.lock().unwrap() = Some((Instant::now(), peers));
            sleep(Duration::from_secs(2)).await;
        }
    }
}

impl Network {
    pub fn start_directory(&self, host: String, base: EndpointAddr, membership: MembershipState) {
        let n = self.clone();
        tokio::spawn(async move {
            loop {
                let mut addr = base.clone();
                if let Ok(Ok(ips)) = timeout(
                    Duration::from_secs(3),
                    tokio::net::lookup_host(host.as_str()),
                )
                .await
                {
                    for ip in ips.take(16) {
                        addr = addr.with_ip_addr(ip);
                    }
                }
                let outcome = n.sync(addr, &membership).await;
                *n.roster.lock().unwrap() = None;
                n.routes.retain(&Roster::new());
                let _ = write_state("online.json", b"{}");
                match outcome {
                    Ok(status) => {
                        n.ep.close().await;
                        *membership.lock().unwrap() = status;
                        break;
                    }
                    Err(err) => eprintln!("station disconnected: {err}"),
                }
                sleep(Duration::from_secs(2)).await;
            }
        });
    }
}
pub fn public_identity(raw: [u8; 32]) -> String {
    SecretKey::from_bytes(&raw).public().to_string()
}
pub fn generate_secret() -> [u8; 32] {
    SecretKey::generate().to_bytes()
}
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub access: bool,
}
pub fn devices() -> Result<Vec<Device>> {
    ensure!(
        fs::metadata(file("online.json"))?.modified()?.elapsed()? < TTL,
        "expired"
    );
    let data: BTreeMap<String, serde_json::Value> =
        serde_json::from_slice(&fs::read(file("online.json"))?)?;
    Ok(data
        .into_iter()
        .map(|(id, v)| Device {
            id,
            name: v["name"].as_str().unwrap_or("").into(),
            access: v["access"] == true,
        })
        .collect())
}
pub fn target() -> Result<String> {
    match fs::read_to_string(file("target")) {
        Ok(t) => Ok(t.trim().to_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("local".into()),
        Err(e) => Err(e.into()),
    }
}
pub fn select(id: &str, me: &str) -> Result<()> {
    if id != "local" {
        ensure!(
            id != me && devices()?.iter().any(|p| p.id == id && p.access),
            "unavailable"
        );
    }
    write_state("target", id.as_bytes())
}
pub fn grants() -> Vec<String> {
    allow()
}
pub fn set_grant(id: &str, enabled: bool) -> Result<()> {
    let mut ids = allow();
    ensure!(
        !ids.iter().any(|s| s == "*"),
        "wildcard managed outside desktop"
    );
    ids.retain(|v| v != id);
    if enabled {
        ensure!(devices()?.iter().any(|p| p.id == id) && id.parse::<iroh::EndpointId>().is_ok());
        ids.push(id.to_string());
    }
    write_state("allow", ids.join("\n").as_bytes())
}
pub fn pause() -> Result<()> {
    write_state("allow", b"")
}
