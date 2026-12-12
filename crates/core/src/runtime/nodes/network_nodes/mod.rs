#[cfg(feature = "nodes_udp")]
mod udp_out;

#[cfg(feature = "nodes_udp")]
mod udp_in;

/// The ports `udp in` nodes listen on, for the editor's `GET /udp-ports/:id`.
pub fn udp_input_ports_in_use() -> Vec<String> {
    #[cfg(feature = "nodes_udp")]
    return udp_in::udp_input_ports_in_use();
    #[cfg(not(feature = "nodes_udp"))]
    Vec::new()
}

#[cfg(feature = "nodes_tcp")]
mod tcp_out;

#[cfg(feature = "nodes_tcp")]
mod tcp_in;

#[cfg(feature = "nodes_tcp")]
mod tcp_get;

#[cfg(feature = "nodes_http")]
mod http_in;

#[cfg(feature = "nodes_http")]
mod http_out;

#[cfg(feature = "nodes_http")]
pub(crate) mod http_request;

#[cfg(feature = "nodes_mqtt")]
mod mqtt_out;

#[cfg(feature = "nodes_mqtt")]
mod mqtt_in;

#[cfg(feature = "nodes_mqtt")]
mod mqtt_broker;

#[cfg(feature = "nodes_websocket")]
mod websocket_listener;

#[cfg(feature = "nodes_websocket")]
mod websocket_in;

#[cfg(feature = "nodes_websocket")]
mod websocket_out;

#[cfg(feature = "nodes_websocket")]
mod websocket_client;

#[cfg(feature = "nodes_websocket")]
pub mod websocket_session;

/// Proxy choice from `*_proxy` / `no_proxy` (Node-RED `lib/proxyHelper.js`).
pub mod proxy_helper;

// Configuration nodes
mod http_proxy_config;
mod tls_config;

#[cfg(any(feature = "nodes_http", feature = "nodes_mqtt"))]
mod pkcs12;
#[cfg(any(feature = "nodes_http", feature = "nodes_mqtt"))]
mod tls_client;

#[cfg(feature = "nodes_tcp")]
mod tcp_session;
