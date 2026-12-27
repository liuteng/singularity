// Run a real local directory and desktop in isolated processes and private directories.
use singularity_p2p::{
    self as sg, Membership,
    enrollment::{JoinTarget, Reply, exchange},
};
use std::{env, fs, process::Command, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

async fn check_health(port: u16) -> anyhow::Result<()> {
    let mut socket = TcpStream::connect(("127.0.0.1", port)).await?;
    socket
        .write_all(
            format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await?;
    let mut reply = String::new();
    socket.read_to_string(&mut reply).await?;
    assert!(reply.starts_with("HTTP/1.1 200"));
    Ok(())
}

fn cli(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_singularity-station"))
        .env("SG_DIR", env::current_dir().unwrap().join("server"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

async fn wait_for(f: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while !f() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("membership transition");
}

#[test]
fn leave_remove_rejoin() {
    let root = env::temp_dir().join(format!(
        "sg-lifecycle-{}",
        sg::public_identity(sg::generate_secret())
    ));
    singularity_platform::private_dir(&root, false).unwrap();
    let mut cmd = Command::new(env::current_exe().unwrap());
    for (key, _) in env::vars_os() {
        if key.to_string_lossy().starts_with("SG_") {
            cmd.env_remove(key);
        }
    }
    let ok = cmd
        .current_dir(&root)
        .args(["--ignored", "--exact", "isolated", "--nocapture"])
        .env("SG_DIR", &root)
        .env("SG_LIFECYCLE_TEST", "1")
        .status()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert!(ok.success());
}

#[tokio::test]
#[ignore = "called by leave_remove_rejoin in a temporary directory"]
async fn isolated() {
    if env::var("SG_LIFECYCLE_TEST").is_err() {
        return;
    }
    let id = cli(&["init"]);
    fs::write("server/members", "").unwrap();
    let host = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let mut server = Command::new(env!("CARGO_BIN_EXE_singularity-station"))
        .env("SG_DIR", env::current_dir().unwrap().join("server"))
        .env("SG_PUBLIC_STATION", &host)
        .env("SG_BIND", &host)
        .arg("station")
        .spawn()
        .unwrap();
    wait_for(|| std::path::Path::new("server/station.sqlite3").exists()).await;
    let status = Command::new(env::current_exe().unwrap())
        .args(["--ignored", "--exact", "client", "--nocapture"])
        .env("SG_JOIN_HOST", host)
        .env("SG_JOIN_ID", id)
        .status()
        .unwrap();
    let _ = server.kill();
    let _ = server.wait();
    assert!(status.success());
}

#[tokio::test]
#[ignore = "called by isolated with pinned loopback station"]
async fn client() {
    if env::var("SG_LIFECYCLE_TEST").is_err() {
        return;
    }
    assert!(env::var("SG_JOIN_HOST").unwrap().starts_with("127.0.0.1:"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = singularity_gateway::desktop(None, listener).unwrap();
    let key = sg::generate_secret();
    let id = sg::public_identity(key);
    let local = serde_json::json!({"port":port});
    fs::write("settings.json", local.to_string()).unwrap();
    // No saved station exists yet. A failed restore must not stop HTTP or
    // prevent a subsequent explicit join on the same listener.
    check_health(port).await.unwrap();
    assert!(app.restore(key).await.is_err());
    check_health(port).await.unwrap();
    let addr = env::var("SG_JOIN_HOST").unwrap();
    let pin = env::var("SG_JOIN_ID").unwrap();
    let manual = JoinTarget::new(&addr.replace("127.0.0.1", "localhost"), &pin).unwrap();
    let mismatched = JoinTarget::new(&addr, &sg::public_identity(sg::generate_secret())).unwrap();
    assert!(mismatched.probe().await.is_err());
    manual.probe().await.unwrap();
    assert!(cli(&["enrolled"]).is_empty());
    for end in [Membership::Left, Membership::Removed, Membership::Left] {
        let code = cli(&["invite"]);
        let Reply::Joined(cfg) = manual.exchange(key, &code).await.unwrap() else {
            panic!("join failed")
        };
        app.attach(key, cfg).await.unwrap();
        let data = fs::read_to_string("settings.json").unwrap();
        assert!(!data.contains(code.trim()));
        let saved: serde_json::Value = serde_json::from_str(&data).unwrap();
        assert_eq!(saved["port"], port);
        assert_eq!(saved["station_id"], pin);
        assert_eq!(saved["station"], manual.host());
        assert!(sg::grants().is_empty());
        check_health(port).await.unwrap();
        wait_for(|| sg::devices().is_ok_and(|d| d.iter().any(|p| p.id == id))).await;
        fs::write("allow", "*").unwrap();
        fs::write("target", "remote").unwrap();
        if end == Membership::Left {
            app.leave().unwrap();
        } else {
            cli(&["remove", &id]);
        }
        wait_for(|| app.membership() == end).await;
        app.detach().unwrap();
        assert!(sg::grants().is_empty() && sg::devices().unwrap().is_empty());
        assert_eq!(sg::target().unwrap(), "local");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read("settings.json").unwrap())
                .unwrap(),
            local
        );
        assert!(cli(&["enrolled"]).is_empty());
        assert!(matches!(
            exchange(key, &code).await.unwrap(),
            Reply::Invalid
        ));
        check_health(port).await.unwrap();
    }
}
