use std::{env, fs, path::PathBuf};
fn main() -> anyhow::Result<()> {
    // The joined CLI node can also restart with its saved configuration.
    if env::args().nth(1).as_deref() == Some("node")
        && env::var_os("SG_STATION").is_none()
        && let Some(dir) = env::var_os("SG_DIR")
    {
        let path = PathBuf::from(dir).join("settings.json");
        if path.exists() {
            let cfg = singularity_p2p::Invite::parse(&fs::read_to_string(path)?)?;
            // Before Tokio or any worker threads start.
            unsafe {
                env::set_var("SG_STATION", cfg.station);
                env::set_var("SG_STATION_ID", cfg.station_id);
                if let Some(url) = cfg.relay {
                    env::set_var("SG_RELAY", url);
                }
                if let Some(ca) = cfg.relay_ca {
                    env::set_var("SG_RELAY_CA", ca);
                }
            }
        }
    }
    tokio::runtime::Runtime::new()?.block_on(singularity_station::cli())
}
