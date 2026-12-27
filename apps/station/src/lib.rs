//! Directory server and the singularity-station CLI.
use anyhow::{Context, Result, ensure};
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{Request, StatusCode},
};
use iroh::{Endpoint, SecretKey, endpoint::Connection};
use serde::{Deserialize, Serialize};
use singularity_gateway::node;
use singularity_p2p::{
    Invite, LEAVE, LEFT, Peer, REMOVED, Roster, TTL, allowed, endpoint, file, generate_secret,
    load_key, select,
};
use singularity_platform as platform;
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};
mod enrollment;
const LOGO_PNG: &[u8] = include_bytes!("../../../assets/logo.png");
fn member_names() -> Result<BTreeMap<String, String>> {
    let mut names = enrollment::members()?;
    names.extend(legacy_names()?);
    ensure!(names.len() <= 64, "pilot capacity exceeded");
    Ok(names)
}
fn legacy_names() -> Result<BTreeMap<String, String>> {
    let names: BTreeMap<_, _> = fs::read_to_string(file("members"))?
        .lines()
        .filter_map(|s| s.trim().split_once(' '))
        .map(|(id, n)| (id.to_owned(), n.trim().to_owned()))
        .collect();
    ensure!(names.len() <= 64, "pilot capacity exceeded");
    Ok(names)
}
type Live = Arc<Mutex<BTreeMap<String, (Instant, Peer)>>>;
async fn register(c: Connection, live: Live) -> Result<()> {
    let id = c.remote_id().to_string();
    loop {
        let (mut tx, mut rx) = timeout(TTL, c.accept_bi()).await??;
        let frame = timeout(Duration::from_secs(3), rx.read_to_end(8192)).await??;
        if frame == LEAVE {
            let me = id.clone();
            tokio::task::spawn_blocking(move || enrollment::leave(&me)).await??;
            live.lock().unwrap().remove(&id);
            tx.write_all(LEFT).await?;
            tx.finish()?;
            let _ = timeout(TTL, tx.stopped()).await;
            return Ok(());
        }
        let mut me: Peer = serde_json::from_slice(&frame)?;
        let names = member_names()?;
        let Some(name) = names.get(&id) else {
            live.lock().unwrap().remove(&id);
            tx.write_all(REMOVED).await?;
            tx.finish()?;
            let _ = timeout(TTL, tx.stopped()).await;
            return Ok(());
        };
        me.name = name.clone();
        ensure!(me.addr.id == c.remote_id() && me.addr.addrs.len() <= 24);
        let snapshot = {
            let mut reg = live.lock().unwrap();
            reg.insert(id.clone(), (Instant::now(), me));
            reg.retain(|k, (at, _)| at.elapsed() < TTL && names.contains_key(k));
            reg.iter()
                .map(|(k, (_, p))| {
                    let mut p = p.clone();
                    // Return only the requesting node's own grant, never other recipients.
                    p.accepts = if allowed(&p.accepts, &id) {
                        vec![id.clone()]
                    } else {
                        vec![]
                    };
                    (k.clone(), p)
                })
                .collect::<Roster>()
        };
        tx.write_all(&serde_json::to_vec(&snapshot)?).await?;
        tx.finish()?;
    }
}
async fn serve_station(ep: Endpoint) -> Result<()> {
    enrollment::migrate()?;
    tokio::spawn(async {
        loop {
            let _ = tokio::task::spawn_blocking(enrollment::cleanup).await;
            sleep(Duration::from_secs(60)).await;
        }
    });
    member_names()?;
    let live = Live::default();
    let config = enrollment::setup(ep.id().to_string()).await?;
    enrollment::console::start(live.clone(), config.as_ref()).await?;
    let slots = Arc::new(tokio::sync::Semaphore::new(16));
    println!("station {}", ep.id());
    while let Some(incoming) = ep.accept().await {
        let live = live.clone();
        let config = config.clone();
        let slots = slots.clone();
        tokio::spawn(async move {
            if let Ok(c) = incoming.await {
                if c.alpn() == singularity_p2p::enrollment::JOIN {
                    if let (Some(cfg), Ok(_permit)) = (config, slots.try_acquire_owned()) {
                        let _ = timeout(Duration::from_secs(6), enrollment::handle(c, cfg)).await;
                    }
                } else {
                    let _ = register(c, live).await;
                }
            }
        });
    }
    Ok(())
}
pub async fn cli() -> Result<()> {
    let cmd = env::args()
        .nth(1)
        .context("init | station | node | list | select <id|local> | passwd <user> | require-invite [on|off] | invite [minutes] [uses] [review] | invites | pending | approve | reject | remove | revoke | enrolled | probe | join [--open]")?;
    let dir = file("");
    ensure!(
        dir.is_absolute(),
        "set SG_DIR to a private, absolute directory"
    );
    platform::private_dir(&dir, true)?;
    match cmd.as_str() {
        "init" => {
            let key = load_key()?;
            for keyfile in ["token", "admin"] {
                if !file(keyfile).exists() {
                    let mut f = platform::new_file(&file(keyfile))?;
                    for b in SecretKey::generate().to_bytes() {
                        write!(f, "{b:02x}")?;
                    }
                }
            }
            println!("{}", key.public());
            Ok(())
        }
        "require-invite" | "passwd" | "invite" | "invites" | "enrolled" | "approve" | "reject"
        | "pending" | "revoke" | "remove" | "probe" | "join" => enrollment::cli(&cmd).await,
        "station" => serve_station(endpoint(load_key()?, true).await?).await,
        "node" => node(endpoint(load_key()?, false).await?).await,
        "list" => {
            ensure!(
                fs::metadata(file("online.json"))?.modified()?.elapsed()? < TTL,
                "directory expired"
            );
            println!("{}", fs::read_to_string(file("online.json"))?);
            Ok(())
        }
        "select" => {
            let t = env::args().nth(2).context("target required")?;
            select(&t, &load_key()?.public().to_string())?;
            println!("selected {t}");
            Ok(())
        }
        _ => anyhow::bail!("unknown command"),
    }
}
