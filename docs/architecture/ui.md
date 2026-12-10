# UI

| Topic | Doc |
|---|---|
| Lexicon | `overview.md` §2 |
| UI rules of the target style | pnex-rust `CLAUDE.md` (UI, i18n and UI lexicon sections) |

## 1. Summary

Today the user interface of PNeX Flow is the Node-RED Editor, served by the binary (D9). The user designs a Flow in the Editor and deploys it to the same process. Later, the application UI moves to Dioxus, with the style and the components of pnex-rust (D10). This migration starts from the pnex-rust skeleton and follows the UI rules of pnex-rust. It is not urgent.

## 2. Concepts

- **Editor**: the Node-RED web editor, built from `3rd-party/node-red` into `target/ui_static` by `build.rs`.
- **Admin API**: the HTTP routes that the Editor calls (`crates/web/src/api.rs`).
- **Shell**: the future Dioxus application around the Flow engine (navigation, status, settings).

```mermaid
---
config:
  layout: elk
---
flowchart LR
    browser[Browser] --> editor[Editor static files]
    browser --> admin[Admin API]
    admin --> engine[Engine]
    shell[Shell, Dioxus, later] -.-> admin
```

## 3. Operation

`build.rs` copies the Editor files and the Node-RED locales to `target/ui_static`. The binary serves them and the Admin API on one address (default `127.0.0.1:1888`). With `--headless`, the binary serves nothing.

## 4. Requirements

1. All that the Editor can produce must work or fail loudly (D8).
2. The Shell must follow the UI rules of pnex-rust: style, components, i18n, lexicon.

## 5. Decisions

- **D9 Node-RED Editor for flow design**.
- **D10 Dioxus shell, later**.

## 6. Remaining work

- Start the Shell from the pnex-rust Dioxus skeleton.
- Open question for the user: does the Shell embed the Node-RED Editor for flow design, or replace it?
- Remove the faked Admin API routes of `docs/journal/2026-12-10-audit.md`.
