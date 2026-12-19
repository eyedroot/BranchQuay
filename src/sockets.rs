use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub project: String,
    pub ips: Vec<IpAddr>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Connection {
    pub from: Endpoint,
    pub to: Endpoint,
    pub source_ip: IpAddr,
    pub target_ip: IpAddr,
    pub source_port: u16,
    pub port: u16,
    pub protocol: String,
    pub state: String,
}
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct Key {
    from: String,
    to: String,
    from_ip: IpAddr,
    to_ip: IpAddr,
    source_port: u16,
    port: u16,
}
#[derive(Default)]
pub struct Tracker {
    known: HashMap<Key, u8>,
}
struct Socket {
    local: IpAddr,
    local_port: u16,
    remote: IpAddr,
    remote_port: u16,
    state: u8,
}
fn address(value: &str) -> Option<(IpAddr, u16)> {
    let (ip, port) = value.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let ip = match ip.len() {
        8 => {
            let b = u32::from_str_radix(ip, 16).ok()?.to_le_bytes();
            IpAddr::V4(Ipv4Addr::from(b))
        }
        32 => {
            let mut b = [0u8; 16];
            for (i, chunk) in ip.as_bytes().chunks_exact(8).enumerate() {
                let word = std::str::from_utf8(chunk).ok()?;
                b[i * 4..i * 4 + 4]
                    .copy_from_slice(&u32::from_str_radix(word, 16).ok()?.to_le_bytes());
            }
            IpAddr::V6(Ipv6Addr::from(b))
        }
        _ => return None,
    };
    Some((normalize(ip), port))
}
fn normalize(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(ip) => ip
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(ip)),
        _ => ip,
    }
}
fn parse(text: &str) -> Vec<Socket> {
    text.lines()
        .take(65536)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            fields.next()?;
            let (local, local_port) = address(fields.next()?)?;
            let (remote, remote_port) = address(fields.next()?)?;
            let state = u8::from_str_radix(fields.next()?, 16).ok()?;
            Some(Socket {
                local,
                local_port,
                remote,
                remote_port,
                state,
            })
        })
        .collect()
}
fn protocol(port: u16) -> String {
    match port {
        5432 => "PostgreSQL",
        3306 => "MySQL",
        27017 => "MongoDB",
        6379 => "Redis",
        1433 => "SQL Server",
        11211 => "Memcached",
        5672 => "AMQP",
        4222 => "NATS",
        9092 => "Kafka",
        _ => "TCP",
    }
    .into()
}
impl Tracker {
    pub fn observe(&mut self, snapshots: &[(Endpoint, String)]) -> Vec<Connection> {
        let parsed: Vec<_> = snapshots
            .iter()
            .map(|(endpoint, text)| (endpoint, parse(text)))
            .collect();
        let mut ips: HashMap<IpAddr, Option<&Endpoint>> = HashMap::new();
        for (e, _) in &parsed {
            for ip in &e.ips {
                ips.entry(normalize(*ip))
                    .and_modify(|v| *v = None)
                    .or_insert(Some(e));
            }
        }
        let mut listeners = HashSet::new();
        for (e, sockets) in &parsed {
            for s in sockets.iter().filter(|s| s.state == 10) {
                listeners.insert((e.id.as_str(), s.local_port));
            }
        }
        let mut found: HashMap<Key, Connection> = HashMap::new();
        for (owner, sockets) in &parsed {
            for socket in sockets {
                if !matches!(socket.state, 1 | 4..=9 | 11)
                    || socket.remote_port == 0
                    || !owner.ips.iter().any(|ip| normalize(*ip) == socket.local)
                {
                    continue;
                }
                let remote = Endpoint {
                    id: format!("db:{}:{}", socket.remote, socket.remote_port),
                    name: format!("{}:{}", socket.remote, socket.remote_port),
                    project: String::new(),
                    ips: vec![socket.remote],
                };
                let external = !ips.contains_key(&socket.remote);
                let other = match ips.get(&socket.remote) {
                    Some(Some(endpoint)) => *endpoint,
                    Some(None) => continue,
                    None if matches!(socket.remote_port, 5432 | 3306 | 27017 | 6379 | 1433)
                        && !socket.remote.is_loopback()
                        && !socket.remote.is_unspecified() =>
                    {
                        &remote
                    }
                    None => continue,
                };
                if owner.id == other.id {
                    continue;
                }
                let forward = Key {
                    from: owner.id.clone(),
                    from_ip: socket.local,
                    to_ip: socket.remote,
                    to: other.id.clone(),
                    source_port: socket.local_port,
                    port: socket.remote_port,
                };
                let reverse = Key {
                    from: other.id.clone(),
                    from_ip: socket.remote,
                    to_ip: socket.local,
                    to: owner.id.clone(),
                    source_port: socket.remote_port,
                    port: socket.local_port,
                };
                let dest_listens =
                    external || listeners.contains(&(other.id.as_str(), socket.remote_port));
                let source_listens = listeners.contains(&(owner.id.as_str(), socket.local_port));
                let direction = match (dest_listens, source_listens) {
                    (true, false) => true,
                    (false, true) => false,
                    _ if self.known.contains_key(&forward) => true,
                    _ if self.known.contains_key(&reverse) => false,
                    _ => continue,
                };
                let (key, from, to) = if direction {
                    (forward, (*owner).clone(), (*other).clone())
                } else {
                    (reverse, (*other).clone(), (*owner).clone())
                };
                let state = match socket.state {
                    1 => "established",
                    6 => "time_wait",
                    _ => "closing",
                };
                let value = Connection {
                    from,
                    to,
                    source_ip: if direction {
                        socket.local
                    } else {
                        socket.remote
                    },
                    target_ip: if direction {
                        socket.remote
                    } else {
                        socket.local
                    },
                    source_port: key.source_port,
                    port: key.port,
                    protocol: protocol(key.port),
                    state: state.into(),
                };
                if found.len() >= 4096 && !found.contains_key(&key) {
                    continue;
                }
                found
                    .entry(key)
                    .and_modify(|existing| {
                        if value.state == "established" {
                            existing.state = value.state.clone()
                        }
                    })
                    .or_insert(value);
            }
        }
        let new_keys: HashSet<_> = found
            .keys()
            .filter(|key| !self.known.contains_key(*key))
            .cloned()
            .collect();
        for age in self.known.values_mut() {
            *age = age.saturating_add(1)
        }
        self.known.retain(|_, age| *age <= 2);
        for key in found.keys() {
            self.known.insert(key.clone(), 0);
        }
        if self.known.len() > 4096 {
            self.known.retain(|_, age| *age == 0);
        }
        let mut result: Vec<_> = found
            .into_iter()
            .filter_map(|(key, value)| new_keys.contains(&key).then_some(value))
            .collect();
        result.sort_by(|a, b| {
            (&a.from.id, &a.to.id, a.source_port, a.port).cmp(&(
                &b.from.id,
                &b.to.id,
                b.source_port,
                b.port,
            ))
        });
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn endpoint(name: &str, ip: &str) -> Endpoint {
        Endpoint {
            id: name.into(),
            name: name.into(),
            project: "demo".into(),
            ips: vec![ip.parse().unwrap()],
        }
    }
    fn row(local: &str, remote: &str, state: &str) -> String {
        format!("  0: {local} {remote} {state} 00000000:00000000 00:00000000 00000000 0 0 0\n")
    }
    #[test]
    fn ipv4_and_ipv6_endianness() {
        assert_eq!(
            address("020011AC:1538"),
            Some(("172.17.0.2".parse().unwrap(), 5432))
        );
        assert_eq!(
            address("00000000000000000000000001000000:1538"),
            Some(("::1".parse().unwrap(), 5432))
        );
    }
    #[test]
    fn direction_and_duplicate_views() {
        let a = endpoint("web", "172.17.0.2");
        let b = endpoint("db", "172.17.0.3");
        let listen = row("00000000:1538", "00000000:0000", "0A");
        let client = row("020011AC:C350", "030011AC:1538", "01");
        let server = row("030011AC:1538", "020011AC:C350", "01");
        let mut tracker = Tracker::default();
        let found = tracker.observe(&[(a, client), (b, format!("{listen}{server}"))]);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (&*found[0].from.id, &*found[0].to.id, found[0].port),
            ("web", "db", 5432)
        );
        assert_eq!(found[0].protocol, "PostgreSQL");
    }
    #[test]
    fn time_wait_short_lived_and_unrelated() {
        let a = endpoint("web", "172.17.0.2");
        let b = endpoint("db", "172.17.0.3");
        let mut tracker = Tracker::default();
        let listen = row("00000000:1538", "00000000:0000", "0A");
        let timewait = row("020011AC:C350", "030011AC:1538", "06");
        let outside = row("020011AC:C351", "08080808:01BB", "01");
        let got = tracker.observe(&[(a, format!("{timewait}{outside}")), (b, listen)]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].state, "time_wait");
        assert!(tracker.observe(&[]).is_empty());
    }
    #[test]
    fn repeated_connections_and_time_wait_are_not_new_events() {
        let a = endpoint("web", "172.17.0.2");
        let b = endpoint("db", "172.17.0.3");
        let listen = row("00000000:1538", "00000000:0000", "0A");
        let mut tracker = Tracker::default();
        let client = row("020011AC:C350", "030011AC:1538", "01");
        assert_eq!(
            tracker
                .observe(&[(a.clone(), client.clone()), (b.clone(), listen.clone())])
                .len(),
            1
        );
        assert!(tracker
            .observe(&[(a.clone(), client), (b.clone(), listen.clone())])
            .is_empty());
        let reverse = row("030011AC:1538", "020011AC:C350", "06");
        assert!(tracker
            .observe(&[(a, String::new()), (b, format!("{listen}{reverse}"))])
            .is_empty());
    }
    #[test]
    fn external_databases_only_and_no_syn() {
        let a = endpoint("web", "172.17.0.2");
        let mut tracker = Tracker::default();
        let db = row("020011AC:C350", "08080808:1538", "01");
        let syn = row("020011AC:C351", "08080808:0CEA", "02");
        let https = row("020011AC:C352", "08080808:01BB", "01");
        let got = tracker.observe(&[(a, format!("{db}{syn}{https}"))]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].to.id, "db:8.8.8.8:5432");
    }
    #[test]
    fn mapped_ipv6_normalizes_to_ipv4() {
        assert_eq!(
            address("0000000000000000FFFF0000020011AC:1538"),
            Some(("172.17.0.2".parse().unwrap(), 5432))
        );
    }
    #[test]
    fn ambiguous_listener_does_not_guess() {
        let a = endpoint("a", "172.17.0.2");
        let b = endpoint("b", "172.17.0.3");
        let mut tracker = Tracker::default();
        assert!(tracker
            .observe(&[
                (a, row("020011AC:C350", "030011AC:1538", "01")),
                (b, String::new())
            ])
            .is_empty());
    }
}
