//! Allowed networks for API keys, agents and administration: list of CIDR entries
//! ("10.0.0.0/8", "192.168.1.5", "2001:db8::/32"). An empty list means: from anywhere.

use std::net::IpAddr;

/// A network: address (as 128 bits, IPv4 mapped into IPv6 ::ffff:0:0/96) and prefix length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Net {
    bits: u128,
    prefix: u8,
}

fn to_bits(ip: IpAddr) -> (u128, u8) {
    match ip {
        IpAddr::V4(v4) => (u128::from(v4.to_ipv6_mapped()), 96),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => (u128::from(v4.to_ipv6_mapped()), 96),
            None => (u128::from(v6), 0),
        },
    }
}

impl Net {
    pub fn parse(text: &str) -> Option<Net> {
        let text = text.trim();
        let (addr, len) = match text.split_once('/') {
            Some((addr, len)) => (addr, Some(len.parse::<u8>().ok()?)),
            None => (text, None),
        };
        let ip: IpAddr = addr.parse().ok()?;
        let (bits, offset) = to_bits(ip);
        let max = if offset == 96 { 32 } else { 128 };
        let len = len.unwrap_or(max);
        if len > max {
            return None;
        }
        let prefix = offset + len;
        Some(Net { bits: bits & mask(prefix), prefix })
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let (bits, _) = to_bits(ip);
        bits & mask(self.prefix) == self.bits
    }

    /// Notation as entered, but normalised (host part cut off).
    pub fn canonical(&self) -> String {
        let v6 = std::net::Ipv6Addr::from(self.bits);
        match v6.to_ipv4_mapped() {
            Some(v4) if self.prefix >= 96 => format!("{v4}/{}", self.prefix - 96),
            _ => format!("{v6}/{}", self.prefix),
        }
    }
}

fn mask(prefix: u8) -> u128 {
    if prefix == 0 { 0 } else { u128::MAX << (128 - prefix as u32) }
}

/// Text separated by commas, spaces or lines into normalised networks; the error names the first invalid entry.
pub fn parse_list(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for part in text.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|p| !p.is_empty()) {
        let net = Net::parse(part)
            .ok_or_else(|| format!("„{part}“ ist kein gültiges Netz (z. B. 10.0.0.0/8 oder 192.168.1.5)."))?;
        let canonical = net.canonical();
        if !out.contains(&canonical) {
            out.push(canonical);
        }
    }
    if out.len() > 50 {
        return Err("Höchstens 50 Netze.".into());
    }
    Ok(out)
}

/// May this address come in? Empty list = yes.
pub fn allowed(networks: &[String], ip: Option<IpAddr>) -> bool {
    if networks.is_empty() {
        return true;
    }
    let Some(ip) = ip else { return false };
    networks.iter().filter_map(|n| Net::parse(n)).any(|net| net.contains(ip))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn ipv4_networks() {
        let net = Net::parse("10.20.0.0/16").unwrap();
        assert!(net.contains(ip("10.20.255.1")));
        assert!(!net.contains(ip("10.21.0.1")));
        assert!(Net::parse("192.168.1.5").unwrap().contains(ip("192.168.1.5")));
        assert!(!Net::parse("192.168.1.5").unwrap().contains(ip("192.168.1.6")));
        assert_eq!(Net::parse("10.20.30.40/16").unwrap().canonical(), "10.20.0.0/16");
        assert!(Net::parse("0.0.0.0/0").unwrap().contains(ip("8.8.8.8")));
        assert!(Net::parse("10.0.0.0/33").is_none());
        assert!(Net::parse("10.0.0/8").is_none());
    }

    #[test]
    fn ipv6_and_mapped_addresses() {
        let net = Net::parse("2001:db8::/32").unwrap();
        assert!(net.contains(ip("2001:db8:1::5")));
        assert!(!net.contains(ip("2001:db9::1")));
        // IPv4 over an IPv6 socket counts as IPv4.
        assert!(Net::parse("172.16.0.0/12").unwrap().contains(ip("::ffff:172.20.1.1")));
        assert!(!Net::parse("2001:db8::/32").unwrap().contains(ip("10.0.0.1")));
    }

    #[test]
    fn lists() {
        assert_eq!(parse_list("10.0.0.0/8, 192.168.1.5\n10.1.2.3/8").unwrap(), vec!["10.0.0.0/8", "192.168.1.5/32"]);
        assert!(parse_list("10.0.0.0/8, quatsch").unwrap_err().contains("quatsch"));
        assert!(parse_list("").unwrap().is_empty());
        assert!(allowed(&[], None));
        assert!(allowed(&["10.0.0.0/8".into()], Some(ip("10.9.9.9"))));
        assert!(!allowed(&["10.0.0.0/8".into()], Some(ip("11.0.0.1"))));
        assert!(!allowed(&["10.0.0.0/8".into()], None));
    }
}
