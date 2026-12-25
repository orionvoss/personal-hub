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
    let config = fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let mut servers = Vec::new();
    for line in config.lines() {
        let mut words = line.split_whitespace();
        if words.next() == Some("nameserver")
            && let Some(ip) = words.next().and_then(|s| s.parse().ok())
        {
            servers.push(SocketAddr::new(ip, 53));
        }
    }
    if servers.is_empty() {
        servers.extend([
            SocketAddr::from(([1, 1, 1, 1], 53)),
            SocketAddr::from(([8, 8, 8, 8], 53)),
        ]);
    }
    resolve(&qname, &servers).await
}

async fn resolve(name: &str, servers: &[SocketAddr]) -> Option<String> {
    for &server in servers.iter().take(3) {
        if let Some(answer) = query_server(name, server).await {
            return Some(answer);
        }
    }
    None
}
async fn query_server(name: &str, resolver: SocketAddr) -> Option<String> {
    let query = encode_ptr_query(name)?;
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
    decode_ptr_response(&buf[..n], &query)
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
    if labels.is_empty() || pkt.get(off) != Some(&0) {
        None
    } else {
        Some(labels.join("."))
    }
}

fn decode_ptr_response(pkt: &[u8], query: &[u8]) -> Option<String> {
    if pkt.len() < query.len()
        || query.len() < 12
        || pkt[..2] != query[..2]
        || pkt[2] & 0xfa != 0x80
        || pkt[3] & 0x40 != 0
        || pkt[4..6] != [0, 1]
        || !pkt[12..query.len()].eq_ignore_ascii_case(&query[12..])
    {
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
        if rtype == 12 && pkt[off - 8..off - 6] == [0, 1] && skip_dns_name(pkt, off)? == off + rdlen
        {
            return read_dns_name(pkt, off);
        }
        off += rdlen;
    }
    None
}

#[tokio::test]
async fn ptr_checks_id_flags_and_tries_next_server() {
    fn answer(q: &[u8]) -> Vec<u8> {
        let mut a = q.to_vec();
        a[2] = 0x81;
        a[3] = 0x80;
        a[7] = 1;
        a.extend([192, 12, 0, 12, 0, 1, 0, 0, 0, 1, 0, 3, 1, b'x', 0]);
        a
    }
    let q = encode_ptr_query("a.test").unwrap();
    for (pos, mask) in [(0, 1), (2, 128), (2, 2), (2, 8), (3, 1), (13, 1)] {
        let mut a = answer(&q);
        a[pos] ^= mask;
        assert!(decode_ptr_response(&a, &q).is_none());
    }
    let mut servers = vec![];
    for bad in [true, false] {
        let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        servers.push(sock.local_addr().unwrap());
        tokio::spawn(async move {
            let mut buf = [0; 512];
            let (n, peer) = sock.recv_from(&mut buf).await.unwrap();
            let mut a = answer(&buf[..n]);
            if bad {
                a[0] ^= 1;
            }
            sock.send_to(&a, peer).await.unwrap();
        });
    }
    assert_eq!(resolve("a.test", &servers).await.as_deref(), Some("x"));
}
