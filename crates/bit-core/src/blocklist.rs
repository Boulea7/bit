use std::net::Ipv4Addr;

/// Sorted, merged IPv4 range blocklist compatible with Transmission/PeerGuardian (.p2p),
/// qBittorrent/eMule (.dat), and plain CIDR lists.
#[derive(Debug, Clone, Default)]
pub struct IpBlocklist {
    ranges: Vec<(u32, u32)>,
}

impl IpBlocklist {
    pub fn parse(content: &str) -> Self {
        let mut ranges = Vec::new();
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                continue;
            }
            if let Some(r) = parse_p2p_line(line)
                .or_else(|| parse_dat_line(line))
                .or_else(|| parse_cidr_or_ip(line))
            {
                ranges.push(r);
            }
        }
        Self::from_ranges(ranges)
    }

    pub fn from_ranges(mut ranges: Vec<(u32, u32)>) -> Self {
        if ranges.is_empty() {
            return Self { ranges };
        }
        ranges.sort_unstable_by_key(|&(s, e)| (s, e));
        let mut merged: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
        for (s, e) in ranges {
            if let Some(last) = merged.last_mut()
                && s <= last.1.saturating_add(1)
            {
                last.1 = last.1.max(e);
                continue;
            }
            merged.push((s, e));
        }
        Self { ranges: merged }
    }

    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub fn contains(&self, ip: Ipv4Addr) -> bool {
        let target = u32::from(ip);
        let idx = self.ranges.partition_point(|&(s, _)| s <= target);
        if idx == 0 {
            return false;
        }
        let (s, e) = self.ranges[idx - 1];
        target >= s && target <= e
    }

    pub fn contains_str(&self, ip_or_addr: &str) -> bool {
        let host = ip_or_addr
            .split(':')
            .next()
            .unwrap_or(ip_or_addr)
            .trim_matches(|c| c == '[' || c == ']');
        host.parse::<Ipv4Addr>()
            .map(|ip| self.contains(ip))
            .unwrap_or(false)
    }
}

fn parse_p2p_line(line: &str) -> Option<(u32, u32)> {
    let (_, rhs) = line.rsplit_once(':')?;
    let (a, b) = rhs.split_once('-')?;
    let start = parse_ip_loose(a)?;
    let end = parse_ip_loose(b)?;
    Some((start.min(end), start.max(end)))
}

fn parse_dat_line(line: &str) -> Option<(u32, u32)> {
    let range_part = line.split(',').next()?.trim();
    let (a, b) = range_part.split_once('-')?;
    let start = parse_ip_loose(a)?;
    let end = parse_ip_loose(b)?;
    Some((start.min(end), start.max(end)))
}

fn parse_cidr_or_ip(line: &str) -> Option<(u32, u32)> {
    let token = line.split_whitespace().next()?;
    if let Some((ip_s, prefix_s)) = token.split_once('/') {
        let ip = parse_ip_loose(ip_s)?;
        let prefix: u32 = prefix_s.parse().ok()?;
        if prefix > 32 {
            return None;
        }
        let mask = if prefix == 0 {
            0u32
        } else {
            !0u32 << (32 - prefix)
        };
        let start = ip & mask;
        let end = start | !mask;
        return Some((start, end));
    }
    let ip = parse_ip_loose(token)?;
    Some((ip, ip))
}

/// Parses both canonical (`1.2.3.4`) and eMule zero-padded (`001.002.003.004`) IPv4 strings.
fn parse_ip_loose(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if let Ok(ip) = trimmed.parse::<Ipv4Addr>() {
        return Some(u32::from(ip));
    }
    let mut parts = trimmed.split('.');
    let a: u8 = parts.next()?.parse().ok()?;
    let b: u8 = parts.next()?.parse().ok()?;
    let c: u8 = parts.next()?.parse().ok()?;
    let d: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(u32::from(Ipv4Addr::new(a, b, c, d)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_p2p_emule_dat_and_cidr_blocklists() {
        let sample = r#"
# Comment
BadPeers:192.0.2.10-192.0.2.20
010.020.030.001 - 010.020.030.005 , 000 , eMule Range
198.51.100.0/24
203.0.113.7
"#;
        let bl = IpBlocklist::parse(sample);
        assert_eq!(bl.len(), 4);
        assert!(bl.contains_str("192.0.2.15:51413"));
        assert!(!bl.contains_str("192.0.2.25:51413"));
        assert!(bl.contains(Ipv4Addr::new(10, 20, 30, 3)));
        assert!(bl.contains(Ipv4Addr::new(198, 51, 100, 200)));
        assert!(bl.contains(Ipv4Addr::new(203, 0, 113, 7)));
    }
}
