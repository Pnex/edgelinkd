"""Ported specs of the runtime API (`@node-red/runtime/lib/api`).

The upstream specs call each function of the runtime API with stubbed runtime parts. In PNeX Flow
the admin API of `crates/web` is the runtime API: each test checks the same behaviour through the
real server (`tests.editor_api.RedServer`), over HTTP or the editor websocket.
"""
