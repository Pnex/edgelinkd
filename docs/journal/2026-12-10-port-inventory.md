# 2026-12-10: inventory of what is not ported

Inventory from the real sources, not from `scripts/specs_diff.json`. Upstream: Node-RED v5.0.9 (`3rd-party/node-red`). The tool is `scripts/spec_inventory.py`.

## 1. Method

- Upstream specs: `mocha --dry-run` on each of the 136 `test/**/*_spec.js` files. Result: 2998 `it()`.
- PNeX Flow specs: the `describe`/`context`/`it` markers of each pytest item, with `PNEX_FLOW_FILE_ENCODINGS_LEGACY=1` as in CI.
- A spec is ported when its full title (describe path and `it`) is in pytest.
- Node types: `registerType` in `@node-red/nodes/core` against `#[flow_node]` and `#[global_node]`.

## 2. Result

| Area | Upstream `it()` | Ported | Of them, skipped |
|---|---|---|---|
| Nodes (`test/nodes`) | 1631 | 1380 | 111 |
| `util` (`util_spec.js`) | 214 | 214 | 12 |
| Context stores (`localfilesystem`, `memory`) | 65 | 43 | 6 |
| Runtime, editor API, registry, editor client | 1088 | 0 | 0 |
| **Total** | **2998** | **1637** | **129** |

Each core node type of Upstream has a Rust implementation. The gaps are in the tests and in the behaviour that the tests check.

## 3. Gaps

### 3.1 Node specs without pytest

The node exists in Rust, but no test checks it.

| Spec | `it()` | Rust code |
|---|---|---|
| `network/32-udpin_spec.js` | 6 | `network_nodes/udp_in.rs` |
| `storage/23-watch_spec.js` | 5 | `storage_nodes/watch.rs` |
| `network/lib/proxyHelper_spec.js` | 239 | `network_nodes/http_proxy_config.rs` |
| `runtime/lib/nodes/context/memory_spec.js` | 22 | `context/memory.rs` |

### 3.2 Skips that break rule 3

Rule 3 of `CLAUDE.md`: a Skip means "out of scope", never "not fixed yet". These Skips record a gap to fix.

| Kind | Skips | Examples |
|---|---|---|
| Limit of the pytest bridge | 36 | no admin API, no log events, no node error events, no binary payload, no redeploy, no close of a node |
| Rust gap | about 15 | `__user_inject_props__`, bulk `POST /debug/:state`, `context.set` array form, `node.on`, change node logs a warning instead of a node error (D8) |
| `http request` features called "out of scope" | 48 | cookies, digest auth, proxy (environment and config node), `tls-config` node, multipart, client certificates |
| Reason without a feature | 2 | `70-XML_spec.js`: "this upstream Node-RED behavior is not supported" |

**Caution:** some reasons are false. The `tls-config` and `http proxy` nodes exist in Rust, but their `http request` Skips call them out of scope.

Skips with a valid reason stay: process environment variables (SEC-3), function `libs` (no Node.js module loader), `$moment`, values that JSON cannot carry (NaN, circular references, `Buffer` identity), JavaScript-only APIs (callback store API, mock store names).

### 3.3 Runtime and editor API specs

These specs test JavaScript modules with stubs. A port tests the same behaviour through the PNeX Flow interfaces: the admin HTTP API and the engine.

| Area | `it()` | Status in PNeX Flow |
|---|---|---|
| `editor-api/admin` (flows, nodes, context, settings, plugins, diagnostics) | 85 | admin API exists, partly faked (audit A2, A3, A5, A7) |
| `editor-api/editor` (comms, library, locales, theme, settings, ui, credentials) | 63 | exists, partly |
| `editor-api/auth` | 60 | `adminAuth` not supported |
| `editor-api/editor/projects`, `sshkeys`, `runtime/api/projects`, `storage/.../projects` | 129 | not supported (git, SSH) |
| `runtime/flows` (Flow, Subflow, Group, util, index) | 133 | engine exists |
| `runtime/nodes` (Node, context index, credentials, index) | 153 | exists, partly |
| `runtime/api` (without projects) | 115 | admin API exists |
| `runtime/storage`, `library`, `settings`, `telemetry`, `plugins`, `multiplayer` | about 140 | partly |
| `registry` | 160 | palette install returns HTTP 501 (`palette.md`) |
| `util` (hooks, log, events, exec, i18n) | 46 | partly |
| `editor-client` | 18 | Upstream editor code, served without change |

## 4. Decisions of the user

- `http request`: all features of §3.2 are in scope: cookies, digest, proxy (env and config node), `tls-config`, multipart, client certificates.
- §3.3: all areas are in scope: core runtime, `adminAuth`, library and storage, Projects (git, SSH).
- Features that need Node.js stay out of scope: `npm install` in the registry, function `libs`, `$moment`. Each one gets a skip with its reason.

## 5. Done on 2026-12-10

| Spec | Result |
|---|---|
| `32-udpin_spec.js` | 6/6, `udp in` rewritten from `32-udp.js` |
| `23-watch_spec.js` | 5/5, `watch` rewritten from `23-watch.js` and `node-watch` |
| `lib/proxyHelper_spec.js` | 239/239, `proxy_helper.rs` ported from `proxyHelper.js` |
| `context/memory_spec.js` | 22/22 |

Object keys now keep the insertion order (`IndexMap`), as in JavaScript. The CSV and debug specs use the upstream expectations again.
