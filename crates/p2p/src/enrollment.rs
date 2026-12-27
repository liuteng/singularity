//! Pin the station identity before transmitting an invitation.
use super::*;
use std::net::SocketAddr;

// Distinct wire request so a missing or malformed code never enrolls by accident.
pub const SELF_JOIN: &[u8] = b"self-join/1";
pub const JOIN: &[u8] = b"singularity/join/1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JoinTarget {
    host: String,
    station_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) entry: Option<String>,
}

pub(crate) fn address(input: &str) -> Result<String> {
    let input = input.trim();
    if let Ok(addr) = input.parse::<SocketAddr>() {
        ensure!(
            addr.port() != 0 && !addr.ip().is_unspecified() && !addr.ip().is_multicast(),
            "请填写可连接的站点地址和 1 至 65535 的 UDP 端口。"
        );
        return Ok(addr.to_string());
    }
    let (host, port) = input
        .rsplit_once(':')
        .context("请填写地址和 UDP 端口，例如 station.example.org:4242。")?;
    let port = port
        .parse::<u16>()
        .ok()
        .filter(|p| *p > 0)
        .context("UDP 端口应为 1 至 65535。")?;
    ensure!(
        host.len() <= 253
            && host.bytes().any(|b| b.is_ascii_alphabetic())
            && host.split('.').all(|label| !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')),
        "请填写 IP 或域名和端口，不含协议或路径。IPv6 地址需要方括号。"
    );
    Ok(format!("{}:{port}", host.to_ascii_lowercase()))
}

impl JoinTarget {
    pub fn new(host: &str, station_id: &str) -> Result<Self> {
        let host = address(host)?;
        let station_id = station_id.trim().to_ascii_lowercase();
        ensure!(
            station_id.len() == 64 && station_id.bytes().all(|b| b.is_ascii_hexdigit()),
            "请填写管理员提供的完整站点公钥（64 位十六进制字符）。"
        );
        let id = station_id
            .parse::<iroh::EndpointId>()
            .context("站点公钥无效，请重新核对。")?;
        ensure!(id.to_string() == station_id, "站点公钥无效，请重新核对。");
        Ok(Self {
            host,
            station_id,
            entry: None,
        })
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            host: String,
            station_id: String,
            entry: Option<String>,
        }
        let fields: Fields = serde_json::from_slice(bytes)?;
        let mut target = Self::new(&fields.host, &fields.station_id)?;
        if let Some(entry) = fields.entry {
            target.set_entry(&entry)?;
        }
        Ok(target)
    }

    pub fn bundled() -> Result<Self> {
        Self::from_json(include_bytes!("../../../config/station.json"))
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn station_id(&self) -> &str {
        &self.station_id
    }

    async fn addresses(&self) -> Result<Vec<SocketAddr>> {
        let ips: Vec<_> = tokio::net::lookup_host(&self.host)
            .await
            .context("无法解析站点地址，请核对域名。")?
            .filter(|addr| !addr.ip().is_unspecified() && !addr.ip().is_multicast())
            .take(16)
            .collect();
        ensure!(!ips.is_empty(), "站点地址没有可用的 IP。");
        Ok(ips)
    }

    fn verify(&self, cfg: &mut Invite, ips: &[SocketAddr]) -> Result<()> {
        ensure!(cfg.station_id == self.station_id, "站点返回的公钥不匹配。");
        // A station reached by DNS may advertise one of the resolved IPs.
        let advertised = address(&cfg.station)?;
        ensure!(
            advertised == self.host
                || advertised
                    .parse::<SocketAddr>()
                    .is_ok_and(|ip| ips.contains(&ip)),
            "站点公布的地址不匹配，请核对管理员提供的地址和端口。"
        );
        cfg.station.clone_from(&self.host);
        Invite::parse(&serde_json::to_string(cfg)?)?;
        Ok(())
    }

    // Probes negotiate the join protocol with a disposable identity. They never
    // open an enrollment stream or read the device's persistent credentials.
    pub async fn probe(&self) -> Result<()> {
        self.request(generate_secret(), None).await.map(|_| ())
    }

    pub async fn exchange(&self, raw: [u8; 32], input: &str) -> Result<Reply> {
        let code = normalize(input)?;
        self.request(raw, Some(code.as_bytes()))
            .await?
            .context("站点未返回登记结果。")
    }

    pub async fn join_open(&self, raw: [u8; 32]) -> Result<Reply> {
        self.request(raw, Some(SELF_JOIN))
            .await?
            .context("站点未返回登记结果。")
    }

    async fn request(&self, raw: [u8; 32], code: Option<&[u8]>) -> Result<Option<Reply>> {
        let ep = Endpoint::builder(presets::Minimal)
            .secret_key(SecretKey::from_bytes(&raw))
            .relay_mode(RelayMode::Disabled)
            .bind()
            .await
            .context("无法创建本机 UDP 连接。")?;
        let result = timeout(Duration::from_secs(12), async {
            let ips = self.addresses().await?;
            let mut addr = EndpointAddr::new(self.station_id.parse()?);
            for ip in &ips {
                addr = addr.with_ip_addr(*ip);
            }
            let c = ep
                .connect(addr, JOIN)
                .await
                .context("连接失败，请核对站点地址、公钥和 UDP 端口。")?;
            let Some(code) = code else { return Ok(None) };
            let (mut tx, mut rx) = c.open_bi().await.context("站点未开启邀请码登记。")?;
            tx.write_all(code).await?;
            tx.finish()?;
            let mut reply: Reply = serde_json::from_slice(&rx.read_to_end(4096).await?)?;
            if let Reply::Joined(cfg) = &mut reply {
                self.verify(cfg, &ips)?;
            }
            Ok::<_, anyhow::Error>(Some(reply))
        })
        .await;
        ep.close().await;
        result.context("连接超时，请检查站点地址、UDP 端口和网络。")?
    }
}

fn resolve(host: Option<String>, pin: Option<String>) -> Result<JoinTarget> {
    match (host, pin) {
        (None, None) => JoinTarget::bundled(),
        (Some(host), Some(pin)) => JoinTarget::new(&host, &pin),
        _ => anyhow::bail!("set SG_JOIN_HOST and SG_JOIN_ID together"),
    }
}
pub fn join_target() -> Result<JoinTarget> {
    let read = |name| {
        env::var_os(name)
            .map(|v| {
                v.into_string()
                    .map_err(|_| anyhow::anyhow!("invalid {name}"))
            })
            .transpose()
    };
    resolve(read("SG_JOIN_HOST")?, read("SG_JOIN_ID")?)
}
#[derive(Clone, Serialize, Deserialize)]
pub enum Reply {
    Joined(Invite),
    InviteRequired,
    Pending,
    Invalid,
    Full,
}
pub fn normalize(input: &str) -> Result<String> {
    let raw = input.trim().to_ascii_uppercase().replace('-', "");
    ensure!(
        raw.len() == 22 && raw.starts_with("SG") && raw[2..].bytes().all(|b| b.is_ascii_hexdigit()),
        "邀请码格式错误"
    );
    Ok(raw)
}
pub async fn exchange(raw: [u8; 32], input: &str) -> Result<Reply> {
    join_target()?.exchange(raw, input).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_station_and_paired_overrides() {
        let default = resolve(None, None).unwrap();
        let host = "127.0.0.1:4242".to_owned();
        let pin = public_identity(generate_secret());
        assert_ne!(default.station_id, pin);
        let custom = resolve(Some(host.clone()), Some(pin.clone())).unwrap();
        assert_eq!(
            (custom.host, custom.station_id),
            (host.clone(), pin.clone())
        );
        assert!(resolve(Some(host.clone()), None).is_err());
        assert!(resolve(None, Some(pin.clone())).is_err());
        assert!(resolve(Some(host), Some("bad".into())).is_err());
        assert!(resolve(Some("127.0.0.1:0".into()), Some(pin)).is_err());
    }

    #[test]
    fn manual_station_input() {
        let pin = public_identity(generate_secret());
        let target = JoinTarget::new(" Station.Example.ORG:5432 ", &pin.to_uppercase()).unwrap();
        assert_eq!(target.host(), "station.example.org:5432");
        assert_eq!(target.station_id(), pin);
        assert_eq!(
            JoinTarget::from_json(&serde_json::to_vec(&target).unwrap()).unwrap(),
            target
        );
        assert!(JoinTarget::new("[::1]:4242", &pin).is_ok());
        for bad in [
            "",
            "a",
            ":4242",
            "a:65536",
            "0.0.0.0:1",
            "https://a:80",
            "a/b:1",
            "a..b:4242",
            "999.1.1.1:4242",
            "host:0",
            "a@b:9",
            "::1:3",
        ] {
            assert!(JoinTarget::new(bad, &pin).is_err(), "{bad}");
        }
        assert!(JoinTarget::new("a:4242", &pin[..63]).is_err());
    }

    #[test]
    fn reject_unexpected_registration_reply() {
        let pin = public_identity(generate_secret());
        let target = JoinTarget::new("station.example.org:4242", &pin).unwrap();
        let ips = ["192.0.2.1:4242".parse().unwrap()];
        let mut cfg = Invite {
            station: "192.0.2.1:4242".into(),
            station_id: pin,
            relay: None,
            relay_ca: None,
        };
        target.verify(&mut cfg, &ips).unwrap();
        assert_eq!(cfg.station, target.host());
        cfg.station = "192.0.2.1:4243".into();
        assert!(target.verify(&mut cfg, &ips).is_err());
        cfg.station = "another.example.org:4242".into();
        assert!(target.verify(&mut cfg, &ips).is_err());
        cfg.station = target.host().into();
        cfg.station_id = public_identity(generate_secret());
        assert!(target.verify(&mut cfg, &ips).is_err());
    }
}
