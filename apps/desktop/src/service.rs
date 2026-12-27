use crate::platform;
use anyhow::{Context, Result, ensure};
use singularity_p2p::{self as station, enrollment::JoinTarget};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Default, Clone, Debug, PartialEq)]
pub struct State {
    pub lan: bool,
    pub ips: Vec<String>,
    pub id: String,
    pub port: u16,
    pub target: String,
    pub peers: Vec<station::Device>,
    pub granted: Vec<String>,
    pub backend: String,
    pub cli: String,
    pub version: String,
    pub models: Vec<String>,
    pub recent: Vec<String>,
    pub checks: usize,
    pub error: String,
    pub connected: bool,
    pub station: String,
    pub station_id: String,
    pub loading_identity: bool,
    pub station_error: String,
    pub joining: bool,
    pub leaving: bool,
    pub join_status: String,
    pub path: String,
}
pub enum Action {
    Lan(bool),
    Select(String),
    Grant(String, bool),
    Pause,
    Check,
    Join(JoinTarget, Option<String>),
    Probe(
        String,
        oneshot::Sender<Result<station::discovery::Discovered>>,
    ),
    Policy(JoinTarget, oneshot::Sender<Result<bool>>),
    ClearJoinStatus,
    Leave,
    Retry(u16),
    RetryStation,
    Quit,
}
#[derive(Clone)]
pub struct Client {
    pub tx: mpsc::Sender<Action>,
    pub rx: watch::Receiver<State>,
}

pub fn prepare() -> Result<(PathBuf, fs::File)> {
    let dir = match env::var_os("SG_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => {
            PathBuf::from(env::var_os(platform::HOME).context(platform::HOME)?).join(platform::DATA)
        }
    };
    ensure!(dir.is_absolute(), "SG_DIR must be absolute");
    singularity_platform::private_dir(&dir, true)?;
    let lock = fs::File::create(dir.join("desktop.lock"))?;
    lock.try_lock().context("Singularity 已在运行")?;
    // Called once before GPUI or the Tokio runtime creates threads.
    unsafe {
        env::set_var("SG_DIR", &dir);
    }
    let settings = dir.join("settings.json");
    if settings.exists() {
        let data: serde_json::Value = serde_json::from_slice(&fs::read(settings)?)?;
        for (name, key) in [
            ("station_id", "SG_STATION_ID"),
            ("station", "SG_STATION"),
            ("relay", "SG_RELAY"),
            ("relay_ca", "SG_RELAY_CA"),
        ] {
            if let Some(v) = data[name].as_str() {
                ensure!(!v.is_empty() && !v.contains('\0'));
                unsafe {
                    env::set_var(key, v);
                }
            }
        }
        if let Some(p) = data["port"].as_u64() {
            ensure!((1024..=65535).contains(&p));
            unsafe {
                env::set_var("PORT", p.to_string());
            }
        }
    }
    Ok((dir, lock))
}
async fn load_identity(dir: PathBuf, demo: bool) -> Result<([u8; 32], bool)> {
    if demo {
        return Ok((station::generate_secret(), false));
    }
    tokio::task::spawn_blocking(move || platform::identity(&dir))
        .await?
        .context(if cfg!(target_os = "macos") {
            "无法读写设备身份。请检查数据目录中的 identity 文件和权限（600），再重试。"
        } else {
            "无法读取设备身份，请检查 Windows 凭据管理器后重试。"
        })
}

async fn enroll(
    dir: PathBuf,
    target: JoinTarget,
    code: Option<String>,
) -> Result<([u8; 32], station::enrollment::Reply)> {
    let (identity, _) = load_identity(dir, false).await?;
    let result = match code {
        Some(code) => target.exchange(identity, &code).await?,
        None => target.join_open(identity).await?,
    };
    Ok((identity, result))
}

async fn resume_station(
    desk: &singularity_gateway::Desktop,
    state: &mut State,
    identity: [u8; 32],
    created: bool,
) -> Result<()> {
    if state.station.is_empty() {
        return Ok(());
    }
    if created {
        // Never carry a former device's sharing grants into a new identity.
        desk.clear_station()
            .context("无法清理原设备的站点配置，请检查目录权限。")?;
        state.station.clear();
        state.station_id.clear();
        state.join_status = "已生成新的设备身份，请重新加入中转站并授权。".into();
    } else {
        desk.restore(identity)
            .await
            .context("中转站初始化失败，请检查站点配置后重试。")?;
        state.id = station::public_identity(identity);
    }
    Ok(())
}

pub fn start(dir: PathBuf) -> (Client, tokio::task::JoinHandle<()>) {
    let (tx, mut commands) = mpsc::channel(16);
    let (publish, rx) = watch::channel(State::default());
    let task = tokio::spawn(async move {
        let mut port = env::var("PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(8787);
        loop {
            match run(&dir, port, &publish, &mut commands).await {
                Ok(()) => break,
                Err(err) => {
                    publish.send_replace(State {
                        port,
                        error: err.to_string(),
                        ..Default::default()
                    });
                }
            }
            match commands.recv().await {
                Some(Action::Retry(p)) => port = p,
                Some(Action::Quit) | None => break,
                _ => continue,
            }
        }
    });
    (Client { tx, rx }, task)
}
// Darwin can let a wildcard socket coexist with a more specific listener.
// Probe the exact loopback listener first. SO_REUSEADDR permits restarting
// over closing sockets; SO_REUSEPORT stays off so active listeners conflict.
fn bind_gateway(port: u16) -> std::io::Result<tokio::net::TcpListener> {
    use std::net::{Ipv4Addr, SocketAddrV4};
    if port != 0 {
        let probe = tokio::net::TcpSocket::new_v4()?;
        #[cfg(unix)]
        probe.set_reuseaddr(true)?;
        probe.bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port).into())?;
        drop(probe.listen(1)?);
    }
    let socket = tokio::net::TcpSocket::new_v4()?;
    #[cfg(unix)]
    socket.set_reuseaddr(true)?;
    socket.bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())?;
    socket.listen(1024)
}
async fn run(
    dir: &Path,
    port: u16,
    publish: &watch::Sender<State>,
    commands: &mut mpsc::Receiver<Action>,
) -> Result<()> {
    let listener = bind_gateway(port).context(format!("无法监听本机端口 {port}"))?;
    let port = listener.local_addr()?.port();
    let demo = env::var_os("SG_DEMO").is_some();
    let bridge = (!demo).then(singularity_bridge::Bridge::default);
    let desk = singularity_gateway::desktop(bridge.clone(), listener)?;
    let _ = fs::remove_file(dir.join("online.json"));
    let (status, rx) = watch::channel((
        if demo {
            "演示模式".into()
        } else {
            "检查中".into()
        },
        String::new(),
        String::new(),
        singularity_bridge::local_models(),
        0usize,
    ));
    let (refresh, mut check) = mpsc::channel(1);
    let worker = bridge.map(|bridge| {
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            loop {
                tokio::select! {
                    _=tick.tick()=>{},
                    item=check.recv()=>if item.is_none(){break}
                }
                let backend = bridge.status().await;
                let cli = bridge.cli_path().await;
                let mut version = String::new();
                if let Some(path) = &cli {
                    let previous = status.borrow().clone();
                    if previous.1 == path.to_string_lossy() && !previous.2.is_empty() {
                        version = previous.2;
                    } else if let Ok(Ok(out)) = tokio::time::timeout(
                        Duration::from_secs(3),
                        singularity_platform::codex_command(path)
                            .arg("--version")
                            .output(),
                    )
                    .await
                        && out.status.success()
                        && let Some(v) = String::from_utf8_lossy(&out.stdout)
                            .split_whitespace()
                            .find(|v| v.starts_with(|c: char| c.is_ascii_digit()))
                    {
                        version = format!("v{}", v.chars().take(18).collect::<String>());
                    }
                }
                let generation = status.borrow().4 + 1;
                status.send_replace((
                    backend,
                    cli.map(|p| p.display().to_string()).unwrap_or_default(),
                    version,
                    singularity_bridge::local_models(),
                    generation,
                ));
            }
        })
    });
    let mut enrollment =
        tokio::task::JoinSet::<Result<([u8; 32], station::enrollment::Reply)>>::new();
    let mut state = State {
        station: env::var("SG_STATION").unwrap_or_default(),
        station_id: env::var("SG_STATION_ID").unwrap_or_default(),
        id: "未连接".into(),
        port,
        ..Default::default()
    };
    let mut loading = tokio::task::JoinSet::new();
    if !state.station.is_empty() || (!demo && cfg!(target_os = "macos")) {
        loading.spawn(load_identity(dir.to_owned(), demo));
    }
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    loop {
        use station::Membership;
        let status = desk.membership();
        if !state.station.is_empty() && matches!(status, Membership::Removed | Membership::Left) {
            match desk.detach() {
                Ok(()) => {
                    state.station.clear();
                    state.station_id.clear();
                    state.error.clear();
                    state.id = "未连接".into();
                    state.join_status = if status == Membership::Left {
                        "已退出中转站，原共享授权已清除。"
                    } else {
                        "此设备已被移出中转站，可按站点当前要求重新加入。"
                    }
                    .into();
                }
                Err(_) => state.error = "已断开连接，无法清理站点配置，请检查目录写入权限。".into(),
            }
        }
        state.loading_identity = !loading.is_empty();
        state.leaving = status == Membership::Leaving;
        state.lan = singularity_gateway::lan::enabled();
        state.ips = singularity_gateway::lan::interfaces()
            .into_iter()
            .map(|i| i.addr.to_string())
            .collect();
        (
            state.backend,
            state.cli,
            state.version,
            state.models,
            state.checks,
        ) = rx.borrow().clone();
        state.recent = desk.recent.snapshot();
        state.target = station::target().unwrap_or_else(|_| "unknown".into());
        state.path = desk.routes.path(&state.target).to_owned();
        state.peers = station::devices().unwrap_or_default();
        state.connected = state.peers.iter().any(|p| p.id == state.id);
        state.peers.retain(|p| p.id != state.id);
        state.granted = station::grants();
        publish.send_if_modified(|old| {
            if old != &state {
                *old = state.clone();
                true
            } else {
                false
            }
        });
        tokio::select! {
            _=tick.tick()=>if desk.gateway.is_finished(){break},
            Some(result)=loading.join_next(),if !loading.is_empty()=>{
                let restored = match result {
                    Ok(Ok((key, created))) => resume_station(&desk, &mut state, key, created).await,
                    Ok(Err(e)) => Err(e),
                    Err(_) => Err(anyhow::anyhow!("设备身份加载失败，请重试。")),
                };
                state.station_error = restored.err().map(|e| e.to_string()).unwrap_or_default();
            }
            Some(result)=enrollment.join_next(),if state.joining=>{
                use station::enrollment::Reply;
                state.joining=false;
                state.join_status=match result{
                    Ok(Ok((identity,Reply::Joined(cfg))))=>{
                        let host=cfg.station.clone();
                        let station_id=cfg.station_id.clone();
                        if desk.attach(identity,cfg).await.is_ok(){
                            state.id=station::public_identity(identity);
                            state.station=host;
                            state.station_id=station_id;
                            String::new()
                        }else{"登记成功，但本机配置未保存。请检查已有站点和授权，再用原码重试。".into()}
                    }
                    Ok(Ok((_,Reply::InviteRequired)))=>"该站点已开启邀请码，请刷新后输入邀请码。".into(),
                    Ok(Ok((_,Reply::Pending)))=>"已提交申请，管理员批准后请在有效期内再次使用原码加入。".into(),
                    Ok(Ok((_,Reply::Invalid)))=>"邀请码无效、已过期或次数已用完，请联系管理员。".into(),
                    Ok(Ok((_,Reply::Full)))=>"站点设备已满，请联系管理员。".into(),
                    Ok(Err(e))=>e.to_string(),
                    Err(_)=>"加入失败，请重试。".into(),
                };
            }
            action=commands.recv()=>{
                let result=match action{
                    Some(Action::ClearJoinStatus)=>{
                        if !state.joining { state.join_status.clear(); }
                        continue
                    }
                    Some(Action::Policy(target,mut reply))=>{
                        tokio::spawn(async move {
                            tokio::select! {
                                _=reply.closed()=>{},
                                r=target.policy()=>{let _=reply.send(r);}
                            }
                        });
                        continue
                    }
                    Some(Action::Probe(entry,mut reply))=>{
                        tokio::spawn(async move {
                            tokio::select! {
                                _=reply.closed()=>{},
                                r=async {
                                    let info = JoinTarget::discover(&entry).await?;
                                    info.target.probe().await?;
                                    Ok(info)
                                }=>{let _=reply.send(r);}
                            }
                        });
                        continue
                    }
                    Some(Action::RetryStation) => {
                        if loading.is_empty() && !state.station_error.is_empty() {
                            state.station_error.clear();
                            loading.spawn(load_identity(dir.to_owned(), demo));
                        }
                        continue
                    }
                    Some(Action::Join(target,code)) if loading.is_empty() && state.station_error.is_empty()=>{
                        if !state.joining&&state.station.is_empty()&&!demo {
                            state.join_status.clear();
                            state.joining=true;
                            enrollment.spawn(enroll(dir.to_owned(),target,code));
                        }else if demo {state.join_status="演示模式不支持注册设备".into();}
                        Ok(())
                    }
                    Some(Action::Join(_, _))=>continue,
                    Some(Action::Leave) if !state.station.is_empty() && !demo && !state.loading_identity && state.station_error.is_empty() => desk.leave(),
                    Some(Action::Leave)=>continue,
                    Some(Action::Select(_) | Action::Grant(_, _)) if state.leaving || state.station.is_empty()=>continue,
                    Some(Action::Lan(on))=>singularity_gateway::lan::enable(on),
                    Some(Action::Select(id))=>station::select(&id,&state.id),
                    Some(Action::Grant(id,on))=>station::set_grant(&id,on),
                    Some(Action::Pause)=>station::pause(),
                    Some(Action::Check)=>{let _=refresh.try_send(());Ok(())}
                    Some(Action::Retry(_))=>continue,
                    Some(Action::Quit)|None=>break
                };
                state.error=if result.is_err(){"操作失败，请检查设备状态和访问权限".into()}else{String::new()};
            }
        }
    }
    drop(refresh);
    if let Some(worker) = worker {
        worker.abort();
    }
    if desk.gateway.is_finished() {
        desk.gateway.await??;
        anyhow::bail!("网关已停止")
    }
    desk.gateway.abort();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn restart_with_an_accepted_connection() {
        let first = bind_gateway(0).unwrap();
        let port = first.local_addr().unwrap().port();
        let _client = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let (_accepted, _) = first.accept().await.unwrap();
        assert!(bind_gateway(port).is_err());
        drop(first);
        let _second = bind_gateway(port).unwrap();
    }
    #[tokio::test]
    async fn occupied_port_fails_before_identity_or_backend() {
        let occupied = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = occupied.local_addr().unwrap();
        let err = bind_gateway(addr.port()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);
        assert_eq!(occupied.local_addr().unwrap(), addr);
    }
}
