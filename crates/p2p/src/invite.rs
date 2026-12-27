use super::*;

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Invite {
    pub station: String,
    pub station_id: String,
    pub relay: Option<String>,
    pub relay_ca: Option<String>,
}
impl Invite {
    pub fn parse(text: &str) -> Result<Self> {
        ensure!(text.len() <= 2048);
        let value: Self = serde_json::from_str(text)?;
        let id = value.station_id.parse::<iroh::EndpointId>()?;
        ensure!(id.to_string() == value.station_id);
        let (host, port) = value.station.rsplit_once(':').context("missing port")?;
        ensure!(port.parse::<u16>()? > 0 && !host.is_empty() && host.len() <= 253);
        ensure!(
            host.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
                || value.station.parse::<std::net::SocketAddr>().is_ok()
        );
        if let Some(relay) = &value.relay {
            let url = relay.parse::<iroh::RelayUrl>()?;
            ensure!(
                relay.starts_with("https://")
                    && relay.is_ascii()
                    && !relay.contains(['@', '\\'])
                    && !relay.chars().any(char::is_whitespace)
                    && url.host_str().is_some()
                    && url.path() == "/"
                    && url.query().is_none()
                    && url.fragment().is_none()
            );
        }
        if let Some(pem) = &value.relay_ca {
            ensure!(value.relay.is_some());
            relay_tls(pem)?;
        }
        Ok(value)
    }
    pub fn save_new(&self) -> Result<()> {
        ensure!(env::var_os("SG_STATION").is_none());
        self.save_desktop()
    }
    pub fn save_desktop(&self) -> Result<()> {
        ensure!(!file("station.id").exists() && allow().is_empty() && target()? == "local");
        let mut data = match fs::read(file("settings.json")) {
            Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
            Err(e) => return Err(e.into()),
        };
        let map = data.as_object_mut().context("settings")?;
        for (k, v) in serde_json::to_value(self)?.as_object().unwrap() {
            ensure!(!map.contains_key(k));
            if !v.is_null() {
                map.insert(k.clone(), v.clone());
            }
        }
        write_state("settings.json", &serde_json::to_vec_pretty(&data)?)
    }
}
#[test]
fn validate_invitation() {
    let key = SecretKey::generate().public().to_string();
    let mut doc = serde_json::json!({"station":"station.example.net:4242","station_id":key,"relay":"https://relay.example.net/"});
    assert!(Invite::parse(&doc.to_string()).is_ok());
    for bad in [
        "http://host/",
        "https://user@host/",
        "https://host/?token=x",
    ] {
        doc["relay"] = bad.into();
        assert!(Invite::parse(&doc.to_string()).is_err());
    }
    doc["relay"] = serde_json::Value::Null;
    doc["station"] = "bad host:0".into();
    assert!(Invite::parse(&doc.to_string()).is_err());
}

pub fn relay_tls(pem: &str) -> Result<iroh_relay::tls::CaTlsConfig> {
    use rustls_pki_types::{CertificateDer, pem::PemObject};
    ensure!(
        pem.trim().starts_with("-----BEGIN CERTIFICATE-----")
            && pem.trim().ends_with("-----END CERTIFICATE-----")
            && pem.matches("-----BEGIN").count() == 1
    );
    Ok(iroh_relay::tls::CaTlsConfig::custom_roots([
        CertificateDer::from_pem_slice(pem.as_bytes())?,
    ]))
}
