#[cfg(unix)]
use std::ffi::CStr;
use std::net::Ipv4Addr;
#[derive(Clone, Debug)]
pub struct Interface {
    pub addr: Ipv4Addr,
    mask: u32,
}

#[cfg(unix)]
pub fn interfaces() -> Vec<Interface> {
    let mut list = Vec::new();
    let mut first = std::ptr::null_mut();
    // getifaddrs retains the linked list and address storage until freeifaddrs.
    unsafe {
        if libc::getifaddrs(&mut first) != 0 {
            return list;
        }
        let mut p = first;
        while !p.is_null() {
            let entry = &*p;
            p = entry.ifa_next;
            if entry.ifa_addr.is_null()
                || entry.ifa_netmask.is_null()
                || entry.ifa_name.is_null()
                || (*entry.ifa_addr).sa_family as i32 != libc::AF_INET
                || entry.ifa_flags & libc::IFF_UP as u32 == 0
            {
                continue;
            }
            let name = CStr::from_ptr(entry.ifa_name).to_bytes();
            if !name.starts_with(b"en") && !name.starts_with(b"bridge") {
                continue;
            }
            let addr = Ipv4Addr::from(
                (*entry.ifa_addr.cast::<libc::sockaddr_in>())
                    .sin_addr
                    .s_addr
                    .to_ne_bytes(),
            );
            let mask = u32::from_be(
                (*entry.ifa_netmask.cast::<libc::sockaddr_in>())
                    .sin_addr
                    .s_addr,
            );
            if addr.is_private() && mask != 0 {
                list.push(Interface { addr, mask });
            }
        }
        libc::freeifaddrs(first);
    }
    list
}
#[cfg(windows)]
pub fn interfaces() -> Vec<Interface> {
    use windows_sys::Win32::NetworkManagement::IpHelper::*;
    fn parse(value: IP_ADDRESS_STRING) -> Option<Ipv4Addr> {
        let bytes = value.String.map(|v| v as u8);
        std::ffi::CStr::from_bytes_until_nul(&bytes)
            .ok()?
            .to_str()
            .ok()?
            .parse()
            .ok()
    }
    let mut result = Vec::new();
    let mut size = 0;
    // The API builds a linked list inside a caller-owned, aligned allocation.
    unsafe {
        GetAdaptersInfo(std::ptr::null_mut(), &mut size);
    }
    if size == 0 {
        return result;
    }
    let mut storage = vec![
        IP_ADAPTER_INFO::default();
        (size as usize).div_ceil(std::mem::size_of::<IP_ADAPTER_INFO>())
    ];
    unsafe {
        if GetAdaptersInfo(storage.as_mut_ptr(), &mut size) != 0 {
            return result;
        }
        let mut current = storage.as_ptr();
        while let Some(adapter) = current.as_ref() {
            current = adapter.Next;
            if !matches!(adapter.Type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211) {
                continue;
            }
            let mut entry = std::ptr::addr_of!(adapter.IpAddressList);
            while let Some(ip) = entry.as_ref() {
                entry = ip.Next;
                if let (Some(addr), Some(mask)) = (parse(ip.IpAddress), parse(ip.IpMask)) {
                    if addr.is_private() && !mask.is_unspecified() {
                        result.push(Interface {
                            addr,
                            mask: u32::from(mask),
                        });
                    }
                }
            }
        }
    }
    result
}
pub fn enabled() -> bool {
    match std::fs::read(super::file("lan")) {
        Ok(b) => b == b"on",
        Err(e) => cfg!(unix) && e.kind() == std::io::ErrorKind::NotFound,
    }
}
pub fn enable(on: bool) -> anyhow::Result<()> {
    super::write_state("lan", if on { b"on" } else { b"off" })
}
pub fn permits(peer: Ipv4Addr, host: &str, port: u16, on: bool, interfaces: &[Interface]) -> bool {
    let Some(host) = host.strip_suffix(&format!(":{port}")) else {
        return false;
    };
    if peer.is_loopback() && matches!(host, "127.0.0.1" | "localhost") {
        return true;
    }
    on && peer.is_private()
        && interfaces.iter().any(|i| {
            host == i.addr.to_string() && (u32::from(i.addr) ^ u32::from(peer)) & i.mask == 0
        })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subnet_boundary() {
        let iface = Interface {
            addr: "192.168.1.7".parse().unwrap(),
            mask: 0xffffff00,
        };
        let test = |ip: &str, h: &str, on| {
            permits(
                ip.parse().unwrap(),
                h,
                8787,
                on,
                std::slice::from_ref(&iface),
            )
        };
        let host = "192.168.1.7:8787";
        assert!(test("127.0.0.1", "localhost:8787", false));
        assert!(test("192.168.1.19", host, true));
        assert!(!test("192.168.1.19", host, false));
        for ip in ["192.168.2.19", "203.0.113.8", "10.0.0.1"] {
            assert!(!test(ip, host, true));
        }
        for h in ["other.test:8787", "127.0.0.1:8787", "192.168.1.7:80"] {
            assert!(!test("192.168.1.19", h, true));
        }
    }
}
