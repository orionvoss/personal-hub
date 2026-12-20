//! Pure RFC 1035 UDP PTR resolver (supports IPv4 & IPv6, zero external crates).

use probe_core::loopback_test_enabled;
use std::{
    fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use tokio::net::UdpSocket;

pub(crate) async fn lookup_ptr(ip: IpAddr) -> Option<String> {
    if loopback_test_enabled() {
        return None;
    }
    let qname = match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            format!("{}.{}.{}.{}.in-addr.arpa", o[3], o[2], o[1], o[0])
        }
        IpAddr::V6(v6) => {
            let mut parts = Vec::with_capacity(34);
            for b in v6.octets().iter().rev() {
                parts.push(format!("{:x}", b & 0x0f));
                parts.push(format!("{:x}", (b >> 4) & 0x0f));
            }
            parts.push("ip6".to_owned());
            parts.push("arpa".to_owned());
            parts.join(".")
        }
    };
    let resolver = read_system_nameserver()
        .unwrap_or(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 53));
    let query = encode_ptr_query(&qname)?;
    let bind_addr: SocketAddr = if resolver.is_ipv6() {
        SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
    } else {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
    };
    let sock = UdpSocket::bind(bind_addr).await.ok()?;
    sock.connect(resolver).await.ok()?;
    sock.send(&query).await.ok()?;
    let mut buf = [0u8; 512];
    let n = tokio::time::timeout(Duration::from_secs(3), sock.recv(&mut buf))
        .await
        .ok()?
        .ok()?;
    decode_ptr_response(&buf[..n])
}

fn read_system_nameserver() -> Option<SocketAddr> {
    let content = fs::read_to_string("/etc/resolv.conf").ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("nameserver")
            && let Ok(ip) = rest.trim().parse::<IpAddr>()
        {
            return Some(SocketAddr::new(ip, 53));
        }
    }
    None
}

fn encode_ptr_query(qname: &str) -> Option<Vec<u8>> {
    let mut pkt = Vec::with_capacity(64);
    let mut id = [0u8; 2];
    getrandom::fill(&mut id).ok()?;
    pkt.extend_from_slice(&id);
    pkt.extend_from_slice(&[0x01, 0x00]); // RD=1
    pkt.extend_from_slice(&[0x00, 0x01]); // QDCOUNT=1
    pkt.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for label in qname.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0);
    pkt.extend_from_slice(&[0x00, 0x0c]); // QTYPE=PTR
    pkt.extend_from_slice(&[0x00, 0x01]); // QCLASS=IN
    Some(pkt)
}

fn skip_dns_name(pkt: &[u8], mut off: usize) -> Option<usize> {
    while off < pkt.len() {
        let len = pkt[off];
        if len == 0 {
            return Some(off + 1);
        }
        if len & 0xc0 == 0xc0 {
            return if off + 1 < pkt.len() {
                Some(off + 2)
            } else {
                None
            };
        }
        off = off.checked_add(1 + len as usize)?;
    }
    None
}

fn read_dns_name(pkt: &[u8], mut off: usize) -> Option<String> {
    let mut labels = Vec::new();
    let mut jumps = 0u8;
    while off < pkt.len() && jumps < 16 {
        let len = pkt[off];
        if len == 0 {
            break;
        }
        if len & 0xc0 == 0xc0 {
            if off + 1 >= pkt.len() {
                return None;
            }
            let ptr = (((len & 0x3f) as usize) << 8) | (pkt[off + 1] as usize);
            off = ptr;
            jumps += 1;
            continue;
        }
        let start = off + 1;
        let end = start.checked_add(len as usize)?;
        if end > pkt.len() {
            return None;
        }
        labels.push(std::str::from_utf8(&pkt[start..end]).ok()?.to_owned());
        off = end;
    }
    if labels.is_empty() {
        None
    } else {
        Some(labels.join("."))
    }
}

fn decode_ptr_response(pkt: &[u8]) -> Option<String> {
    if pkt.len() < 12 {
        return None;
    }
    let rcode = pkt[3] & 0x0f;
    if rcode != 0 {
        return None;
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]) as usize;
    let mut off = 12;
    for _ in 0..qdcount {
        off = skip_dns_name(pkt, off)? + 4;
    }
    for _ in 0..ancount {
        off = skip_dns_name(pkt, off)?;
        if off + 10 > pkt.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([pkt[off], pkt[off + 1]]);
        let rdlen = u16::from_be_bytes([pkt[off + 8], pkt[off + 9]]) as usize;
        off += 10;
        if off + rdlen > pkt.len() {
            return None;
        }
        if rtype == 12 {
            return read_dns_name(pkt, off);
        }
        off += rdlen;
    }
    None
}
