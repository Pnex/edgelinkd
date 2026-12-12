//! The node types that were in the core of Node-RED and moved to a module of their own: port of
//! upstream `@node-red/registry/lib/deprecated.js`. A flow that uses one of them without its
//! module has a missing type: the module tells the user what to add.

use serde_json::{Value, json};

const NODES: &[(&str, &str)] = &[
    ("irc in", "node-red-node-irc"),
    ("irc out", "node-red-node-irc"),
    ("irc-server", "node-red-node-irc"),
    ("arduino in", "node-red-node-arduino"),
    ("arduino out", "node-red-node-arduino"),
    ("arduino-board", "node-red-node-arduino"),
    ("redis out", "node-red-node-redis"),
    ("mongodb", "node-red-node-mongodb"),
    ("mongodb out", "node-red-node-mongodb"),
    ("serial in", "node-red-node-serialport"),
    ("serial out", "node-red-node-serialport"),
    ("serial-port", "node-red-node-serialport"),
    ("twitter-credentials", "node-red-node-twitter"),
    ("twitter in", "node-red-node-twitter"),
    ("twitter out", "node-red-node-twitter"),
    ("e-mail", "node-red-node-email"),
    ("e-mail in", "node-red-node-email"),
    ("feedparse", "node-red-node-feedparser"),
    ("sentiment", "node-red-node-sentiment"),
    ("tail", "node-red-node-tail"),
    ("rpi-gpio in", "node-red-node-pi-gpio"),
    ("rpi-gpio out", "node-red-node-pi-gpio"),
    ("rpi-mouse", "node-red-node-pi-gpio"),
    ("rpi-keyboard", "node-red-node-pi-gpio"),
];

/// Upstream `deprecated.get(type)`: `{"module": <module>}`, or `None` for a type that never was in
/// the core.
pub fn get(type_name: &str) -> Option<Value> {
    NODES.iter().find(|(t, _)| *t == type_name).map(|(_, module)| json!({"module": module}))
}
