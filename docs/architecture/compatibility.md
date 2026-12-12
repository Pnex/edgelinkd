# Compatibility

| Topic | Doc |
|---|---|
| Lexicon | `overview.md` §2 |
| Node porting procedure | `.claude/skills/port-node-red-node/SKILL.md` |

## 1. Summary

This doc says how PNeX Flow stays compatible with Node-RED. The reference is Upstream: the Node-RED checkout `3rd-party/node-red`, at v5.0.9. Compatibility is conditional (D1). What we ship behaves like Upstream. What we do not ship fails with an error (D8). The Spec tests prove the first part (D7).

## 2. Concepts

- **Supported feature**: a Node, option or property type that PNeX Flow offers. It must behave like Upstream.
- **Out-of-scope feature**: a feature that we do not offer. Its cost in memory or binary size is too high, or it needs the Node.js ecosystem.
- **Skip**: a Spec test with `@pytest.mark.skip(reason=...)`. The reason names the Out-of-scope feature and why.
- **Coverage report**: the output of `scripts/specs_diff.py`. It compares the Upstream `it()` titles with the pytest titles.

```mermaid
---
config:
  layout: elk
---
flowchart LR
    up[Upstream it] --> port{Supported?}
    port -->|yes| test[Spec test passes]
    port -->|no, but recognised| skip[Skip + NotSupported]
    port -->|no| absent[absent from report]
    test --> report[Coverage report]
    skip --> report
    absent --> report
```

## 3. Operation

### 3.1 Spec tests

1. Implement the Node in Rust.
2. Port the Upstream `it()` tests to pytest, with the same titles.
3. Register the pair in `scripts/specs_diff.json`.
4. Regenerate the Coverage report: `task specs`. It writes `tests/REDNODES-SPECS-DIFF.md`.

`specs_diff.py` collects with `-p no:skip`, so a Skip counts as covered. The `reason=` string is the only record of the gap. The Coverage report is an audit, not a target: 100 % is not a goal.

### 3.2 Upgrade to a new Node-RED release (D12)

```mermaid
---
config:
  layout: elk
---
flowchart LR
    bump[Move submodule to new tag] --> build[Build Editor]
    build --> diff[specs_diff.py]
    diff --> port[Port new and changed it]
    port --> fix[Fix the runtime]
    fix --> green[CI green]
```

The `-`/`+` pairs of the Coverage report show the changed titles.

### 3.3 Build features

| Feature | Content | Default |
|---|---|---|
| `nodes_file_encodings` | legacy text encodings of `encoding_rs` for the file nodes | yes |
| `file_encodings_legacy` | more single-byte code pages, tables generated from iconv-lite (MIT) by `scripts/generate_file_encodings.cjs` | in `full` |
| `nodes_serialport` | `serial in`, `serial out`, `serial request`, `serial control` | yes |
| `nodes_cbor` | `cbor` | yes |

The Editor files of the Plug-ins come from `3rd-party/node-red-nodes`. Node.js is not necessary at runtime.

## 4. Requirements

1. A test title must be equal to its Upstream title.
2. A Skip must never apply to a Supported feature.
3. An Out-of-scope feature that the Editor can produce must fail at deploy or at runtime, with `PnexFlowError::NotSupported` or a Node error.
4. Do not edit `tests/REDNODES-SPECS-DIFF.md` by hand.

## 5. Decisions

- **D1 Embedded first, compatible where supported** (`overview.md`).
- **D7 Spec tests are the contract**.
- **D8 Fail loudly**.
- **D12 Upgrade with Upstream**.

## 6. Interfaces

Known Out-of-scope features:

| Feature | Behaviour |
|---|---|
| Third-party login (`POST /auth/token`) | HTTP 501, `error: "not_supported"` |
| Palette install, remove (`POST /nodes`, `DELETE /nodes/{module}`) | HTTP 501 (`palette.md`) |
| Serial CTS/DSR output control | configuration error at deploy |
| External modules of the `function` node (`libs`) | deploy error, as upstream with `functionExternalModules: false` |
| Node modules written in JavaScript (`RED.nodes.registerType`) | no loader. Node types are Rust and register at build time (D5) |
| `$moment` in JSONata | expression error |
| A `logging` logger with a JavaScript `handler` | `NotSupported` when the Engine loads |
| TLS keys and PKCS#12 files encrypted with 3DES, RC2 or RC4 (AES only) | `NotSupported` at the connection. Node.js 18 and later also refuse RC2 and RC4 |
| Several context stores and no `default` (Node-RED takes the first store) | configuration error at start. The settings table has no order |

Deploy: `POST /flows` reads the `Node-RED-Deployment-Type` header (`full`, `flows`, `nodes`, `reload`). `Engine::deploy_flows` compares the new configuration with the running one (`flows_util::diff_configs`). A `nodes` deploy restarts the changed and removed nodes. A `flows` deploy also restarts the linked and rewired nodes. The other nodes keep running and get their new wires. Another value gives HTTP 400.

Config nodes of a flow (a config node with a `z`): the flow builds them before its other nodes, in the order of the flows JSON. A config node that refers to another config node of the flow is built after it. A loop of references gives the deploy error `Circular config node dependency detected`. The flow stops its config nodes after its other nodes. `${NAME}` in a config node of a flow reads the environment of the flow.

Missing node types: when the flows use a node type that the registry does not have, the engine does not start. It logs `Waiting for missing types to be registered:` and each type, and the editor gets the `runtime-state` notification with the error `missing-types`. A partial deploy needs a configuration without missing types. An embedder that leaves node types out on purpose can set `runtime.engine.missing_types = "placeholder"`. Then each node of a missing type runs as the inert `unknown` node, the flows start, and the engine logs each missing type as a warning. The default is `"wait"`, the upstream behaviour.

Flows module: `runtime::flows_module::FlowsModule` is the upstream `flows/index.js`. It reads the flows from a `FlowStorage` (`load`), saves the deployed flows without their credentials (`set_flows`), and owns the engine. It also gives `each_node`, `check_type_in_use` (error code `type_in_use`) and `add_flow`.

Flow settings: `runtime.flow.node_close_timeout` is the Node-RED `nodeCloseTimeout`, in milliseconds (default 15000). A stop waits this long for each node. A node that closes later reports `Error stopping node: Close timed out`. An error that a node raises again on the message of its own error stops at the tenth catch, with the warning `Message exceeded maximum number of catches`.

Environment variables of type `cred` read the credentials of their owner: `credentials.map` of the `global-config` node, the credentials of the tab, the group or the subflow (instance first, then template).

Context settings: `runtime.context` is the Node-RED `contextStorage` (`default`, `stores.<name>.provider`). The top-level keys `functionGlobalContext` and `exportGlobalContextKeys` have the Node-RED meaning.

Editor settings that the runtime reads: `web.editorTheme.codeEditor.lib` (`monaco`, `ace`, `basic`, other values give `basic`) and `web.editorTheme.schemes` (`light`, `dark`).

The Python test bridge encodes a binary value as `{"$__el_type":"Buffer","data":[...]}` (`tests/PYTHON-BUFFER-BRIDGE.md`).

## 7. Remaining work

- Upgrade to the latest Node-RED release (D12): see `roadmap.md`.
- Fix the faked behaviours of `docs/journal/2026-12-10-audit.md`. They break requirement 3.
- Serial nodes: test on a real device.
- Admin API context routes (`/context/...`): they return empty data. Connect them to the context manager.
- A partial deploy restarts the whole flow when a group of the flow changes. Node-RED restarts only the changed nodes.
