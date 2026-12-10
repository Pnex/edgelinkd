//! `udp in`: port of the input node of Node-RED's `32-udp.js`.
//!
//! The socket binds the port on every address (`server.bind(port)`), with `SO_REUSEADDR`. The
//! interface is only used to join a multicast group. Nodes that listen on the same port share one
//! socket, as upstream's `udpInputPortsInUse` does, and each one receives every datagram.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, LazyLock, Mutex, Weak};

use base64::Engine as _;
use serde::Deserialize;
use tokio::net::UdpSocket;
use tokio::sync::broadcast;

use crate::runtime::flow::Flow;
use crate::runtime::nodes::*;
use pnex_flow_macro::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
enum UdpIpV {
    #[serde(rename = "udp4")]
    #[default]
    V4,
    #[serde(rename = "udp6")]
    V6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
enum DataType {
    #[serde(rename = "utf8")]
    Utf8,
    #[serde(rename = "base64")]
    Base64,
    #[serde(rename = "buffer")]
    #[default]
    Buffer,
}

#[derive(Deserialize, Debug)]
struct UdpInNodeConfig {
    #[serde(default)]
    group: String,

    #[serde(default, deserialize_with = "deser_port")]
    port: Option<u16>,

    #[serde(default)]
    datatype: DataType,

    /// An interface name (`eth0`) or an address. Upstream reads it as a name when it has no `.`.
    #[serde(default)]
    iface: String,

    /// The string `"true"` listens to a multicast group (upstream `== "true"`, which no boolean matches).
    #[serde(default, deserialize_with = "deser_multicast")]
    multicast: bool,

    #[serde(default)]
    ipv: UdpIpV,
}

/// The editor writes the port as a string, a hand-written flow as a number. Empty means unset.
fn deser_port<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u16>, D::Error> {
    use serde::de::Error;
    match serde_json::Value::deserialize(d)? {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(s) if s.trim().is_empty() => Ok(None),
        serde_json::Value::String(s) => {
            s.trim().parse().map(Some).map_err(|_| D::Error::custom("udp: port number not valid"))
        }
        serde_json::Value::Number(n) => n
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| D::Error::custom("udp: port number not valid")),
        _ => Err(D::Error::custom("udp: port number not valid")),
    }
}

fn deser_multicast<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_str() == Some("true"))
}

type Datagram = Arc<(Vec<u8>, SocketAddr)>;

/// One bound port, shared by all the `udp in` nodes that listen on it.
struct SharedSocket {
    socket: Arc<UdpSocket>,
    tx: broadcast::Sender<Datagram>,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for SharedSocket {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

/// Upstream's `udpInputPortsInUse`. A port stays bound while one node still holds it.
// shortcut: upstream closes the shared socket when the first of its nodes closes; we keep it
// until the last one closes, which only differs while a partial redeploy restarts one of them.
static PORTS_IN_USE: LazyLock<Mutex<HashMap<u16, Weak<SharedSocket>>>> = LazyLock::new(Default::default);

pub(super) fn udp_input_ports_in_use() -> Vec<String> {
    let ports = PORTS_IN_USE.lock().expect("udp ports lock");
    ports.iter().filter(|(_, s)| s.strong_count() > 0).map(|(p, _)| p.to_string()).collect()
}

#[derive(Debug)]
#[flow_node("udp in", red_name = "udp")]
struct UdpInNode {
    base: BaseFlowNodeState,
    config: UdpInNodeConfig,
}

impl UdpInNode {
    fn build(
        _flow: &Flow,
        state: BaseFlowNodeState,
        config: &RedFlowNodeConfig,
        _options: Option<&config::Config>,
    ) -> crate::Result<Box<dyn FlowNodeBehavior>> {
        let config = UdpInNodeConfig::deserialize(&config.rest)?;
        Ok(Box::new(UdpInNode { base: state, config }))
    }

    fn create_message(&self, data: &[u8], remote: SocketAddr) -> MsgHandle {
        let payload = match self.config.datatype {
            DataType::Base64 => Variant::String(base64::engine::general_purpose::STANDARD.encode(data)),
            // `Buffer.toString('utf8')` replaces invalid sequences with U+FFFD, as this does.
            DataType::Utf8 => Variant::String(String::from_utf8_lossy(data).into_owned()),
            DataType::Buffer => Variant::Bytes(data.to_vec()),
        };
        let ip = remote.ip().to_string();
        let mut body = VariantObjectMap::new();
        body.insert("payload".into(), payload);
        body.insert("fromip".into(), Variant::String(format!("{ip}:{}", remote.port())));
        body.insert("ip".into(), Variant::String(ip));
        body.insert("port".into(), Variant::from(remote.port() as i64));
        MsgHandle::with_properties(body)
    }

    fn log_info(&self, text: String) {
        log::info!("[udp in:{}] {text}", self.name());
        self.publish_node_log("INFO", text);
    }

    /// Upstream turns an interface name into one of its addresses, and warns when it is unknown.
    fn resolve_iface(&self) -> Option<IpAddr> {
        let iface = self.config.iface.trim();
        if iface.is_empty() {
            return None;
        }
        if iface.contains('.') {
            return match iface.parse() {
                Ok(ip) => Some(ip),
                Err(_) => {
                    self.warn_iface_not_found(iface);
                    None
                }
            };
        }
        let want_v4 = self.config.ipv == UdpIpV::V4;
        let found = if_addrs::get_if_addrs()
            .ok()
            .and_then(|all| all.into_iter().find(|i| i.name == iface && i.ip().is_ipv4() == want_v4).map(|i| i.ip()));
        if found.is_none() {
            self.warn_iface_not_found(iface);
        }
        found
    }

    fn warn_iface_not_found(&self, iface: &str) {
        let text = format!("udp: interface {iface} not found");
        log::warn!("[udp in:{}] {text}", self.name());
        self.publish_node_log("WARN", text);
    }

    fn bind(&self, port: u16) -> std::io::Result<UdpSocket> {
        use socket2::{Domain, Protocol, Socket, Type};
        let (domain, addr) = match self.config.ipv {
            UdpIpV::V4 => (Domain::IPV4, SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), port)),
            UdpIpV::V6 => (Domain::IPV6, SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), port)),
        };
        let socket = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?; // dgram `reuseAddr: true`
        if self.config.ipv == UdpIpV::V6 {
            socket.set_only_v6(false)?; // Node.js udp6 sockets also receive IPv4 (`::ffff:a.b.c.d`).
        }
        socket.set_nonblocking(true)?;
        socket.bind(&addr.into())?;
        UdpSocket::from_std(socket.into())
    }

    /// Bind error text, as upstream's `server.on("error")` handler writes it.
    fn bind_error_text(&self, port: u16, err: &std::io::Error) -> String {
        if err.kind() == std::io::ErrorKind::PermissionDenied && port < 1024 {
            "UDP access error, you may need root access for ports below 1024".to_owned()
        } else {
            format!("error: {err}")
        }
    }

    /// Upstream's `bind` callback for `multicast == "true"`. Returns the error text, if any.
    fn join_multicast(&self, socket: &UdpSocket, iface: Option<IpAddr>) -> Result<(), String> {
        socket.set_broadcast(true).map_err(|e| format!("error: {e}"))?;
        let group: IpAddr = self.config.group.trim().parse().map_err(|_| "Bad Multicast Address".to_owned())?;
        let sock = socket2::SockRef::from(socket);
        let result = match group {
            IpAddr::V4(group) => {
                let _ = sock.set_multicast_loop_v4(false);
                sock.set_multicast_ttl_v4(128).and_then(|_| {
                    let iface = match iface {
                        Some(IpAddr::V4(a)) => a,
                        _ => Ipv4Addr::UNSPECIFIED,
                    };
                    socket.join_multicast_v4(group, iface)
                })
            }
            IpAddr::V6(group) => {
                let _ = sock.set_multicast_loop_v6(false);
                sock.set_multicast_hops_v6(128).and_then(|_| socket.join_multicast_v6(&group, iface_index(iface)))
            }
        };
        result.map_err(|e| match e.raw_os_error() {
            Some(code) if code == EINVAL => "Bad Multicast Address".to_owned(),
            Some(code) if code == ENODEV => "Must be ip address of the required interface".to_owned(),
            _ => format!("error: {e}"),
        })
    }

    fn leave_multicast(&self, socket: &UdpSocket, iface: Option<IpAddr>) {
        match self.config.group.trim().parse::<IpAddr>() {
            Ok(IpAddr::V4(group)) => {
                let iface = match iface {
                    Some(IpAddr::V4(a)) => a,
                    _ => Ipv4Addr::UNSPECIFIED,
                };
                let _ = socket.leave_multicast_v4(group, iface);
            }
            Ok(IpAddr::V6(group)) => {
                let _ = socket.leave_multicast_v6(&group, iface_index(iface));
            }
            Err(_) => {}
        }
    }

    /// Bind the port, or share the socket another node already bound on it.
    async fn acquire(&self, port: u16, iface: Option<IpAddr>, cancel: &CancellationToken) -> Option<Arc<SharedSocket>> {
        let existing = PORTS_IN_USE.lock().expect("udp ports lock").get(&port).and_then(Weak::upgrade);
        if let Some(shared) = existing {
            self.log_info(format!("udp: port {port} already in use"));
            return Some(shared);
        }
        let socket = match self.bind(port) {
            Ok(s) => Arc::new(s),
            Err(e) => {
                self.report_error_text(self.bind_error_text(port, &e), cancel.clone()).await;
                return None;
            }
        };
        if self.config.multicast {
            match self.join_multicast(&socket, iface) {
                Ok(()) => self.log_info(format!("udp multicast group {}", self.config.group)),
                Err(text) => self.report_error_text(text, cancel.clone()).await,
            }
        }
        let host = iface
            .map(|i| i.to_string())
            .unwrap_or_else(|| socket.local_addr().map(|a| a.ip().to_string()).unwrap_or_default());
        self.log_info(format!("udp listener at {host}:{}", socket.local_addr().map(|a| a.port()).unwrap_or(port)));

        let (tx, _) = broadcast::channel(256);
        let reader = {
            let socket = socket.clone();
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 65536];
                // Upstream closes the socket on an error; the nodes see the channel close.
                while let Ok((len, remote)) = socket.recv_from(&mut buffer).await {
                    let _ = tx.send(Arc::new((buffer[..len].to_vec(), remote)));
                }
            })
        };
        let shared = Arc::new(SharedSocket { socket, tx, reader });
        PORTS_IN_USE.lock().expect("udp ports lock").insert(port, Arc::downgrade(&shared));
        Some(shared)
    }
}

#[cfg(unix)]
const EINVAL: i32 = libc::EINVAL;
#[cfg(unix)]
const ENODEV: i32 = libc::ENODEV;
#[cfg(not(unix))]
const EINVAL: i32 = 10022; // WSAEINVAL
#[cfg(not(unix))]
const ENODEV: i32 = 10049; // WSAEADDRNOTAVAIL: Windows reports an unknown interface address so

/// The interface index an IPv6 group is joined on: the one that holds `iface`, else 0 (any).
fn iface_index(iface: Option<IpAddr>) -> u32 {
    let Some(ip) = iface else { return 0 };
    if_addrs::get_if_addrs()
        .ok()
        .and_then(|all| all.into_iter().find(|i| i.ip() == ip))
        .and_then(|i| i.index)
        .unwrap_or(0)
}

#[async_trait::async_trait]
impl FlowNodeBehavior for UdpInNode {
    fn get_base(&self) -> &BaseFlowNodeState {
        &self.base
    }

    async fn run(self: Arc<Self>, stop_token: CancellationToken) {
        let port = self.config.port.unwrap_or(0);
        let iface = self.resolve_iface();
        let Some(shared) = self.acquire(port, iface, &stop_token).await else {
            return;
        };
        if let Some(resolved) = iface {
            let text = format!("{} : {resolved}", self.config.iface);
            self.report_status(StatusObject { text: Some(text), ..Default::default() }, stop_token.clone()).await;
        }

        let mut rx = shared.tx.subscribe();
        loop {
            tokio::select! {
                _ = stop_token.cancelled() => break,
                received = rx.recv() => match received {
                    Ok(datagram) => {
                        let msg = self.create_message(&datagram.0, datagram.1);
                        if let Err(e) = self.fan_out_one(Envelope { port: 0, msg }, stop_token.clone()).await {
                            self.report_error_text(format!("error: {e}"), stop_token.clone()).await;
                        }
                    }
                    // A slow flow lost datagrams: UDP gives no delivery promise, so go on.
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                },
            }
        }

        if self.config.multicast {
            self.leave_multicast(&shared.socket, iface);
        }
        drop(shared);
        PORTS_IN_USE.lock().expect("udp ports lock").retain(|_, s| s.strong_count() > 0);
        self.log_info("udp listener stopped".to_owned());
        self.report_status(StatusObject::default(), CancellationToken::new()).await;
    }
}
