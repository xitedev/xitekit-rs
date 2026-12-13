//! Which addresses a client metadata document may be fetched from (D243 item 4): globally
//! routable unicast only, as an allowlist, so every special-purpose range is refused.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether `ip` is a globally routable unicast address. IPv4: everything but the special
/// ranges of RFC 6890 and its successors (this network, private, shared CGNAT, loopback,
/// link-local, IETF protocol assignments, documentation, 6to4 relay, benchmarking, multicast,
/// reserved, broadcast). IPv6: only `2000::/3` (so IPv4-mapped, NAT64, unique-local,
/// link-local, multicast and the unspecified address are refused), minus the IETF protocol
/// assignments (`2001::/23`, Teredo included), documentation (`2001:db8::/32`, `3fff::/20`)
/// and 6to4 (`2002::/16`).
#[must_use]
pub fn is_global_unicast(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_global_v4(v4),
        IpAddr::V6(v6) => is_global_v6(v6),
    }
}

fn in_v4(ip: Ipv4Addr, net: [u8; 4], bits: u32) -> bool {
    let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
    u32::from(ip) & mask == u32::from(Ipv4Addr::from(net)) & mask
}

fn is_global_v4(ip: Ipv4Addr) -> bool {
    const SPECIAL: &[([u8; 4], u32)] = &[
        ([0, 0, 0, 0], 8),
        ([10, 0, 0, 0], 8),
        ([100, 64, 0, 0], 10),
        ([127, 0, 0, 0], 8),
        ([169, 254, 0, 0], 16),
        ([172, 16, 0, 0], 12),
        ([192, 0, 0, 0], 24),
        ([192, 0, 2, 0], 24),
        ([192, 88, 99, 0], 24),
        ([192, 168, 0, 0], 16),
        ([198, 18, 0, 0], 15),
        ([198, 51, 100, 0], 24),
        ([203, 0, 113, 0], 24),
        ([224, 0, 0, 0], 4),
        ([240, 0, 0, 0], 4),
    ];
    !SPECIAL.iter().any(|(net, bits)| in_v4(ip, *net, *bits))
}

fn in_v6(ip: Ipv6Addr, net: [u16; 8], bits: u32) -> bool {
    let mask = u128::MAX.checked_shl(128 - bits).unwrap_or(0);
    u128::from(ip) & mask == u128::from(Ipv6Addr::from(net)) & mask
}

fn is_global_v6(ip: Ipv6Addr) -> bool {
    in_v6(ip, [0x2000, 0, 0, 0, 0, 0, 0, 0], 3)
        && !in_v6(ip, [0x2001, 0, 0, 0, 0, 0, 0, 0], 23)
        && !in_v6(ip, [0x2001, 0x0db8, 0, 0, 0, 0, 0, 0], 32)
        && !in_v6(ip, [0x2002, 0, 0, 0, 0, 0, 0, 0], 16)
        && !in_v6(ip, [0x3fff, 0, 0, 0, 0, 0, 0, 0], 20)
}

#[cfg(test)]
mod tests {
    use super::is_global_unicast;

    #[test]
    fn only_global_unicast_passes() {
        for public in [
            "1.1.1.1",
            "8.8.8.8",
            "160.79.104.10",
            "2606:4700::1111",
            "2a00:1450::1",
        ] {
            assert!(is_global_unicast(public.parse().unwrap()), "{public}");
        }
        for special in [
            "0.0.0.0",
            "0.1.2.3",
            "10.1.2.3",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.8",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.19.255.255",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            "fc00::1",
            "fd12::1",
            "fe80::1",
            "ff02::1",
            "2001::1",
            "2001:db8::1",
            "2002::1",
            "3fff::1",
        ] {
            assert!(!is_global_unicast(special.parse().unwrap()), "{special}");
        }
    }
}
