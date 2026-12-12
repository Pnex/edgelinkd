# Palette management

## 1. Summary

The **Manage palette** dialog of the Editor uses the `/nodes` routes of the Admin API. PNeX Flow links its Node types into the binary (D5). So the Admin API lists the Node sets, gives their Editor HTML and their message catalogs, and enables or disables them. It does not install or remove a module: these operations need npm and the Node.js module loader.

## 2. Concepts

- **Module**: the package of a Node type, `MetaNode::module` (`node-red` for the core Nodes, the crate package name for a Plug-in).
- **Node set**: a group of Node types of one module, `<module>/<set>` (`MetaNode::red_id`). The Admin API enables and disables Node sets.
- **Node states file**: `<userDir>/.config.nodes.json`, the enabled state of each Node set, as Upstream.

```mermaid
---
config:
  layout: elk
---
flowchart LR
    editor[Editor] -->|PUT /nodes/module/set| admin[Admin API]
    admin --> registry[Registry]
    admin -->|save| states[.config.nodes.json]
    states -->|load at start| registry
    registry -->|enabled types| engine[Engine]
```

## 3. Operation

At start, `App::new` reads the Node states file and disables the Node sets that it marks `enabled: false`. A missing file changes nothing.

`PUT /nodes/<module>/<set>` with `{"enabled": false}` disables a Node set. The Admin API refuses it with `type_in_use` when the flows use one of its types. Then it saves the Node states file and sends the `notification/node/disabled` message on `/comms`. `PUT /nodes/<module>` does the same for each Node set of the module.

`Registry::get` does not give the types of a disabled Node set. A deploy that uses one of them has missing types: the Engine does not start the flows, as Upstream (`compatibility.md` §6). `GET /nodes` without `Accept: application/json` gives the Editor HTML of the enabled Node sets only.

## 4. Requirements

1. `GET /nodes`, `GET /nodes/<module>` and `GET /nodes/<module>/<set>` must give the same `enabled` state.
2. A `PUT` without `enabled` must give HTTP 400, `invalid_request`.
3. An unknown module or Node set must give `not_found`: HTTP 404 for a `GET`, HTTP 400 for a `PUT` (Upstream status).
4. The state of a Node set must stay after a restart.
5. `POST /nodes` and `DELETE /nodes/<module>` must never answer a success.

## 5. Decisions

- **D5 Static Node registration** (`overview.md`).
- **D8 Fail loudly**.

## 6. Interfaces

| Route | Behaviour |
|---|---|
| `GET /nodes` | Node sets (`Accept: application/json`), else the Editor HTML and the help of the Nodes in the language of the request |
| `GET /nodes/messages` | message catalogs of the Node sets of the Plug-ins |
| `GET /nodes/<module>`, `GET /nodes/<module>/<set>` | module or Node set, HTTP 404 `not_found` when unknown |
| `GET /nodes/<module>/<set>/messages` | message catalog of the Node set |
| `PUT /nodes/<module>`, `PUT /nodes/<module>/<set>` | `{"enabled": bool}`, see §3 |
| `POST /nodes` | HTTP 400, `not_supported` (no npm). Without `module`: HTTP 400, `invalid_request` |
| `DELETE /nodes/<module>` | HTTP 400, `Unrecognised module: <module>` (a linked module is not a user module). Unknown module: HTTP 404 |
| `GET /icons` | the icon files of each module |
| `GET /resources/<module>/<path>` | a file of `nodes/<module>/resources` in the static directory. A path that leaves it: HTTP 404 |

Settings (`[web]`): `GET /settings` gives `externalModules.palette.allowInstall` and `allowUpload` as `false`, so the Editor shows no install action.

## 7. Remaining work

- Node set names: some Plug-ins have one Node set for each Node type. The Upstream package has one Node set for several types (for example `node-red-node-serialport`).
