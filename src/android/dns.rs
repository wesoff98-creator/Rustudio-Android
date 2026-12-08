//! A last-resort name resolver for a device whose system resolver refuses.
//!
//! On the phone this was written for, `getaddrinfo` answers every Roblox host
//! with "No address associated with hostname" while every other app on the
//! device is online: the editor's network check fails, the account signs out
//! ("could not reach Roblox") and the Toolbox stays empty. When the system
//! resolver fails, this asks the network's own DNS servers - the ones
//! `ConnectivityManager.getLinkProperties(network).getDnsServers()` reports
//! for the active link, then 1.1.1.1 and 8.8.8.8 - directly over UDP, and
//! hands the addresses back to ureq
//! (crates/rustudio-account/src/http.rs, `set_dns_fallback`).
//!
//! A direct UDP query to port 53 is a different path from netd's resolver,
//! which is the point: it keeps working when `getaddrinfo` does not.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::Duration;

const QUERY_TIMEOUT: Duration = Duration::from_millis(2500);

/// Installs the fallback in the account crate's HTTP stack. Called once, at
/// start (src/android/mod.rs, `run`).
pub fn install() {
    rustudio_account::http::set_dns_fallback(resolve);
}

/// The active link's DNS servers, then two public ones.
pub fn servers() -> Vec<IpAddr> {
    let mut out = Vec::new();
    for s in java_dns_servers() {
        if let Ok(ip) = s.parse::<IpAddr>() {
            // A link-local IPv6 server needs a scope id the socket does not
            // have here; it would only ever time out.
            if let IpAddr::V6(v6) = ip {
                if (v6.segments()[0] & 0xffc0) == 0xfe80 {
                    continue;
                }
            }
            out.push(ip);
        }
    }
    out.push(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)));
    out.push(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)));
    out
}

/// `host` resolved through the system's DNS servers. `Err` names every server
/// that was tried and what it answered, so the next log line is decisive.
pub fn resolve(host: &str) -> Result<Vec<IpAddr>, String> {
    let servers = servers();
    let mut errors: Vec<String> = Vec::new();
    let id = (std::process::id() as u16) ^ (host.len() as u16);
    for (i, server) in servers.iter().enumerate() {
        let mut addrs = Vec::new();
        let mut answered = false;
        for qtype in [1u16, 28u16] {
            match query(*server, host, qtype, id.wrapping_add(i as u16)) {
                Ok(v) => {
                    answered = true;
                    addrs.extend(v);
                }
                Err(e) => errors.push(format!("{server}: {e}")),
            }
        }
        if answered && !addrs.is_empty() {
            log::warn!(
                "dns: the system resolver could not name {host}; {} answered with {} address(es)",
                server,
                addrs.len()
            );
            return Ok(addrs);
        }
    }
    Err(format!("no DNS server answered: {}", errors.join("; ")))
}

/// One UDP query for `qtype` (1 = A, 28 = AAAA) against `server`.
fn query(server: IpAddr, host: &str, qtype: u16, id: u16) -> Result<Vec<IpAddr>, String> {
    let mut pkt = Vec::with_capacity(48);
    pkt.extend_from_slice(&id.to_be_bytes());
    pkt.extend_from_slice(&[0x01, 0x00]); // recursion desired
    pkt.extend_from_slice(&1u16.to_be_bytes()); // one question
    pkt.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // no answer/authority/additional
    for label in host.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("{host}: not a name"));
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0);
    pkt.extend_from_slice(&qtype.to_be_bytes());
    pkt.extend_from_slice(&1u16.to_be_bytes()); // class IN

    let bind: SocketAddr = if server.is_ipv4() {
        SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))
    } else {
        SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))
    };
    let sock = UdpSocket::bind(bind).map_err(|e| format!("socket: {e}"))?;
    let _ = sock.set_read_timeout(Some(QUERY_TIMEOUT));
    sock.connect(SocketAddr::new(server, 53)).map_err(|e| format!("connect: {e}"))?;
    sock.send(&pkt).map_err(|e| format!("send: {e}"))?;
    let mut buf = [0u8; 1232];
    let n = sock.recv(&mut buf).map_err(|e| format!("no reply: {e}"))?;
    parse(&buf[..n], id)
}

fn parse(msg: &[u8], id: u16) -> Result<Vec<IpAddr>, String> {
    if msg.len() < 12 {
        return Err("short reply".into());
    }
    if u16::from_be_bytes([msg[0], msg[1]]) != id {
        return Err("reply for another query".into());
    }
    let rcode = msg[3] & 0x0f;
    if rcode != 0 {
        return Err(format!("rcode {rcode}"));
    }
    let questions = u16::from_be_bytes([msg[4], msg[5]]) as usize;
    let answers = u16::from_be_bytes([msg[6], msg[7]]) as usize;
    let mut i = 12;
    for _ in 0..questions {
        i = skip_name(msg, i)? + 4;
        if i > msg.len() {
            return Err("truncated question".into());
        }
    }
    let mut out = Vec::new();
    for _ in 0..answers {
        i = skip_name(msg, i)?;
        if i + 10 > msg.len() {
            return Err("truncated answer".into());
        }
        let ty = u16::from_be_bytes([msg[i], msg[i + 1]]);
        let rdlen = u16::from_be_bytes([msg[i + 8], msg[i + 9]]) as usize;
        i += 10;
        if i + rdlen > msg.len() {
            return Err("truncated record".into());
        }
        match (ty, rdlen) {
            (1, 4) => out.push(IpAddr::V4(Ipv4Addr::new(msg[i], msg[i + 1], msg[i + 2], msg[i + 3]))),
            (28, 16) => {
                let mut a = [0u8; 16];
                a.copy_from_slice(&msg[i..i + 16]);
                out.push(IpAddr::V6(Ipv6Addr::from(a)));
            }
            _ => {}
        }
        i += rdlen;
    }
    if out.is_empty() {
        return Err("no addresses".into());
    }
    Ok(out)
}

/// Past a name in a DNS message (labels, or a compression pointer).
fn skip_name(msg: &[u8], mut i: usize) -> Result<usize, String> {
    loop {
        if i >= msg.len() {
            return Err("truncated name".into());
        }
        let b = msg[i];
        if b & 0xc0 == 0xc0 {
            return Ok(i + 2);
        }
        if b == 0 {
            return Ok(i + 1);
        }
        i += 1 + b as usize;
    }
}

/// The active link's DNS servers as the system reports them
/// (`RustudioActivity.activeDnsServers`, a comma-separated list).
fn java_dns_servers() -> Vec<String> {
    let r: Result<String, String> = crate::android::jni::with_activity(|env, activity| {
        use jni::{jni_sig, jni_str};
        let s = env
            .call_method(activity, jni_str!("activeDnsServers"), jni_sig!("()Ljava/lang/String;"), &[])?
            .l()?;
        if s.is_null() {
            return Ok(String::new());
        }
        let s = env.as_cast::<jni::objects::JString>(&s)?;
        Ok((*s).to_string())
    });
    match r {
        Ok(csv) => csv.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        Err(e) => {
            log::warn!("dns: the active network's DNS servers are unknown: {e}");
            Vec::new()
        }
    }
}
