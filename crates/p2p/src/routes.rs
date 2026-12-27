use super::*;
type Slot = Arc<tokio::sync::Mutex<Option<Connection>>>;

#[derive(Clone, Default)]
pub struct Routes(Arc<Mutex<BTreeMap<String, Slot>>>);

fn selected(c: &Connection) -> Option<&'static str> {
    if c.close_reason().is_some() {
        return None;
    }
    c.paths().iter().find(|p| p.is_selected()).and_then(|p| {
        if p.is_ip() {
            Some("direct")
        } else if p.is_relay() {
            Some("relay")
        } else {
            None
        }
    })
}
fn path_ready(path: Option<&str>, elapsed: Duration) -> bool {
    match path {
        Some("direct") => true,
        Some("relay") => elapsed >= Duration::from_secs(3),
        _ => false,
    }
}

impl Routes {
    pub fn path(&self, id: &str) -> &'static str {
        if id == "local" {
            return "local";
        }
        let Some(slot) = self.0.lock().unwrap().get(id).cloned() else {
            return "idle";
        };
        let Ok(guard) = slot.try_lock() else {
            return "connecting";
        };
        guard.as_ref().and_then(selected).unwrap_or("idle")
    }
    pub(super) fn retain(&self, roster: &Roster) {
        self.0
            .lock()
            .unwrap()
            .retain(|id, _| roster.get(id).is_some_and(|p| !p.accepts.is_empty()));
    }
    pub async fn connect(&self, ep: &Endpoint, id: &str, addr: EndpointAddr) -> Result<Connection> {
        ensure!(addr.id.to_string() == id);
        let slot = self
            .0
            .lock()
            .unwrap()
            .entry(id.to_owned())
            .or_default()
            .clone();
        // Only connection establishment is serialized. Each request uses its own QUIC stream.
        let mut guard = slot.lock().await;
        if let Some(c) = guard.as_ref().filter(|c| c.close_reason().is_none()) {
            return Ok(c.clone());
        }
        *guard = None;
        let c = timeout(Duration::from_secs(12), ep.connect(addr, INFER)).await??;
        ensure!(c.remote_id().to_string() == id);
        // Iroh can use a relay for negotiation while punching holes. Hold inference
        // bytes back for a short direct-path window, once per new connection.
        let start = Instant::now();
        loop {
            ensure!(c.close_reason().is_none() && start.elapsed() < Duration::from_secs(6));
            if path_ready(selected(&c), start.elapsed()) {
                break;
            }
            sleep(Duration::from_millis(40)).await;
        }
        *guard = Some(c.clone());
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_is_immediately_ready() {
        assert!(path_ready(Some("direct"), Duration::ZERO));
    }

    #[test]
    fn relay_waits_for_direct() {
        assert!(!path_ready(Some("relay"), Duration::from_millis(2999)));
    }

    #[test]
    fn relay_can_send_after_grace_period() {
        assert!(path_ready(Some("relay"), Duration::from_secs(3)));
    }

    #[test]
    fn missing_path_never_sends() {
        assert!(!path_ready(None, Duration::from_secs(5)));
    }

    #[test]
    fn local_and_uncached_targets_are_distinct() {
        let routes = Routes::default();
        assert_eq!(routes.path("local"), "local");
        assert_eq!(routes.path("peer"), "idle");
    }

    #[test]
    fn missing_member_drops_cached_slot() {
        let routes = Routes::default();
        let slot = Slot::default();
        routes
            .0
            .lock()
            .unwrap()
            .insert("peer".to_owned(), slot.clone());
        let _connecting = slot.try_lock().unwrap();
        assert_eq!(routes.path("peer"), "connecting");
        routes.retain(&Roster::new());
        assert_eq!(routes.path("peer"), "idle");
    }
}
