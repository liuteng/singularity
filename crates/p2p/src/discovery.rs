//! Public, credential-free bootstrap. Only the UDP port, pin and policy come
//! from HTTPS. The user-supplied hostname is also used for the Iroh handshake.
use super::*;
use crate::enrollment::{JoinTarget, address};
use std::net::{IpAddr, SocketAddr};

pub const PATH: &str = "/.well-known/singularity";
const MAX_INFO: usize = 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StationInfo {
    pub udp_port: u16,
    pub require_invite: bool,
    pub station_id: String,
}

fn parse_entry(input: &str) -> Result<reqwest::Url> {
    let raw = input.trim();
    ensure!(
        raw.len() <= 260
            && raw.bytes().all(|c| c.is_ascii_graphic())
            && !raw.contains(['@', '\\', '?', '#', '%']),
        "请填写 HTTPS 站点地址，不含账号、参数或片段。"
    );
    let authority = raw.strip_prefix("https://").unwrap_or(raw);
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    let authority = authority.strip_suffix("/login").unwrap_or(authority);
    ensure!(
        !authority.contains('/') && !authority.ends_with(':'),
        "请填写 HTTPS 地址，不含其他路径。"
    );
    let url =
        reqwest::Url::parse(&format!("https://{authority}")).context("HTTPS 站点地址无效。")?;
    let host = url.host_str().context("请填写站点主机名。")?;
    let port = url.port_or_known_default().context("站点端口无效。")?;
    address(&format!("{host}:{port}"))?;
    // Reject URL parsers' implicit rewrites of short, octal or numeric IPv4.
    let canonical = format!("{host}:{port}");
    let exact = authority.eq_ignore_ascii_case(host) || authority.eq_ignore_ascii_case(&canonical);
    ensure!(
        exact
            || authority
                .parse::<SocketAddr>()
                .is_ok_and(|a| a.to_string() == canonical)
            || authority
                .parse::<IpAddr>()
                .is_ok_and(|a| a.to_string() == host),
        "请填写完整的站点 IP 或域名。"
    );
    Ok(url)
}

pub fn public_entry(authority: &str) -> Result<reqwest::Url> {
    ensure!(!authority.contains('/'), "invalid HTTPS authority");
    parse_entry(authority)
}

#[derive(Clone, Debug)]
pub struct Discovered {
    pub target: JoinTarget,
    pub require_invite: bool,
}

impl StationInfo {
    fn resolve(self, entry: &reqwest::Url) -> Result<Discovered> {
        let host = entry.host_str().context("站点地址无效。")?;
        let mut target = JoinTarget::new(&format!("{host}:{}", self.udp_port), &self.station_id)?;
        target.set_entry(&entry.origin().ascii_serialization())?;
        Ok(Discovered {
            target,
            require_invite: self.require_invite,
        })
    }
}

impl JoinTarget {
    pub fn entry(&self) -> &str {
        self.entry.as_deref().unwrap_or_else(|| self.host())
    }

    pub(crate) fn set_entry(&mut self, input: &str) -> Result<()> {
        let url = parse_entry(input)?;
        ensure!(
            url.host_str() == self.host().rsplit_once(':').map(|v| v.0),
            "保存的站点主机名不匹配。"
        );
        let origin = url.origin().ascii_serialization();
        ensure!(origin.len() <= 260, "站点地址过长。");
        self.entry = Some(origin);
        Ok(())
    }

    fn pins() -> Result<BTreeMap<String, String>> {
        match fs::read(file("station-pins.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("无法读取已保存的站点身份。"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn changed_pin(&self) -> Result<Option<String>> {
        let mut pins = Self::pins()?;
        let default = Self::bundled()?;
        let old = pins.remove(self.entry()).or_else(|| {
            (default.entry() == self.entry() || default.host() == self.host())
                .then(|| default.station_id().to_string())
        });
        Ok(old.filter(|id| id != self.station_id()))
    }

    pub fn remember(&self) -> Result<()> {
        if self.entry.is_some() {
            let mut pins = Self::pins()?;
            pins.insert(self.entry().to_string(), self.station_id().to_string());
            write_state("station-pins.json", &serde_json::to_vec(&pins)?)?;
        }
        Ok(())
    }

    pub async fn policy(&self) -> Result<bool> {
        let Some(entry) = &self.entry else {
            return Ok(true);
        };
        let info = Self::discover(entry).await?;
        ensure!(
            info.target == *self,
            "站点身份或端口已变化，请在手动配置中重新核对。"
        );
        Ok(info.require_invite)
    }

    pub async fn discover(input: &str) -> Result<Discovered> {
        let entry = parse_entry(input)?;
        // Match Iroh's installed crypto backend and retain platform certificate checks.
        let _ = iroh_relay::tls::default_provider()
            .as_ref()
            .clone()
            .install_default();
        let client = reqwest::Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(7))
            .build()?;
        let mut response = client
            .get(entry.join(PATH)?)
            .send()
            .await
            .context("HTTPS 连接失败，请检查地址、网络和站点证书。")?;
        ensure!(
            response.status() == reqwest::StatusCode::OK,
            "站点未提供 HTTPS 发现服务，请核对地址或联系管理员。"
        );
        ensure!(
            response
                .content_length()
                .is_none_or(|n| n <= MAX_INFO as u64),
            "站点响应过大。"
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(bytes.len() + chunk.len() <= MAX_INFO, "站点响应过大。");
            bytes.extend_from_slice(&chunk);
        }
        let info: StationInfo = serde_json::from_slice(&bytes).context("站点发现信息无效。")?;
        info.resolve(&entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_keeps_original_authority() {
        for (input, expected) in [
            ("Station.example.org", "https://station.example.org"),
            ("https://192.0.2.10:443/login", "https://192.0.2.10"),
            ("[2001:db8::1]:8443", "https://[2001:db8::1]:8443"),
        ] {
            assert_eq!(
                parse_entry(input).unwrap().origin().ascii_serialization(),
                expected
            );
        }
        for bad in [
            "",
            "http://host",
            "user@domain",
            "https://a:b@host/",
            "url:0",
            "https://host/?key=x",
            "127.1",
            "1234",
            "0.0.0.0",
            "host/bad",
            "host#abc",
            "a/../b",
            "host:65536",
        ] {
            assert!(parse_entry(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn require_explicit_policy_and_valid_pinned_identity() {
        let key = public_identity(generate_secret());
        let raw = serde_json::json!({"station_id":key,"udp_port":4242});
        assert!(serde_json::from_value::<StationInfo>(raw).is_err());
        let origin = parse_entry("station.example.org").unwrap();
        let info = StationInfo {
            station_id: key.clone(),
            udp_port: 4242,
            require_invite: false,
        }
        .resolve(&origin)
        .unwrap();
        assert_eq!(info.target.host(), "station.example.org:4242");
        assert_eq!(info.target.entry(), "https://station.example.org");
        assert_eq!(info.target.station_id(), key);
        assert!(!info.require_invite);
        let mut saved = serde_json::to_value(&info.target).unwrap();
        assert_eq!(
            JoinTarget::from_json(&serde_json::to_vec(&saved).unwrap()).unwrap(),
            info.target
        );
        saved["entry"] = "https://other.example.org".into();
        assert!(JoinTarget::from_json(&serde_json::to_vec(&saved).unwrap()).is_err());
        assert!(
            StationInfo {
                station_id: key,
                udp_port: 0,
                require_invite: true
            }
            .resolve(&origin)
            .is_err()
        );
        assert!(
            StationInfo {
                station_id: String::new(),
                udp_port: 4242,
                require_invite: false
            }
            .resolve(&origin)
            .is_err()
        );
    }
}
