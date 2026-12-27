use singularity_bridge::Bridge;
use singularity_gateway::desktop;
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let port: u16 = std::env::var("PORT")?.parse()?;
    let dir = std::env::var("SG_DIR")?;
    anyhow::ensure!(
        std::path::Path::new(&dir).is_absolute() && std::env::var_os("SG_STATION").is_none()
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let bridge = Bridge::default();
    let node = desktop(Some(bridge.clone()), listener)?;
    println!("Codex {}", bridge.status().await);
    node.gateway.await?
}
