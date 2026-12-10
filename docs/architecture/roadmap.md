# Roadmap

| Topic | Doc |
|---|---|
| Lexicon and decisions | `overview.md` §2, §5 |

## 1. Summary

This page says what comes next. It does not tell what is done: git keeps that. Each domain has one line and a link to the "Remaining work" section of its doc.

## 2. Phases

```mermaid
---
config:
  layout: elk
---
flowchart LR
    p0[P0 Fork and docs] --> p1[P1 Audit debt]
    p1 --> p2[P2 Node-RED upgrade]
    p2 --> p3[P3 Dioxus Shell]
```

| Phase | Content | Exit test |
|---|---|---|
| P0 Fork and docs | rename, `main` branch, docs base, graphify | done when CI is green on `main` |
| P1 Audit debt | remove the faked behaviours of the audit | each finding of `2026-12-10-audit.md` closed, with a test |
| P2 Node-RED upgrade | move `3rd-party/node-red` to the latest release (D12) | Coverage report without new `-`/`+` pairs, CI green |
| P3 Dioxus Shell | Shell from the pnex-rust skeleton (D10) | Shell starts, opens the Editor, deploys a Flow |

## 3. Domains

| Domain | Next | Doc |
|---|---|---|
| Compatibility | Node-RED upgrade, serial test on a device | `compatibility.md` §7 |
| UI | Dioxus Shell, Editor embed or replace | `ui.md` §6 |
| Palette | enable/disable of compiled-in modules | `palette.md` |
| Licensing | legal check | `licensing.md` §6 |

## 4. Open choices for the user

- Shell: embed the Node-RED Editor, or replace it (`ui.md`).
- Which Node-RED release is the target of P2.
- Detach the GitHub repository from the `oldrev/edgelinkd` fork network.
