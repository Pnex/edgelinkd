//! `RED.hooks` (`pnex_flow_core::runtime::hooks`) for the ported `hooks_spec.js` and the hook
//! specs of `Node_spec.js` and `Flow_spec.js`.
//!
//! A Python handler gets the payload as Python data: the object given to `hooks_trigger`, or a
//! dict for a runtime event. In a runtime event, `msgRef` is the identity of the message handle,
//! and the handler can change `msg`, `cloneMessage` and `destination.id` (in `preRoute`).
//! The handler forms are the upstream ones: `f(payload)` returns `False` to halt, `async f(payload)`
//! resolves `False` to halt, `f(payload, done)` calls `done()`, `done(False)` or `done(err)`.

use std::sync::{Arc, Mutex};

use pnex_flow_core::runtime::hooks::{self, HookFlow, HookFn, HookNodeRef, HookPayload, SendEvent};
use pnex_flow_core::runtime::model::{ElementId, Msg, MsgHandle};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyCFunction};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::json::{json_value_to_py_object, message_to_bridge_json, py_object_to_json_value};

fn runtime_err(e: impl std::fmt::Display) -> PyErr {
    pyo3::exceptions::PyRuntimeError::new_err(e.to_string())
}

fn node_json(node: &HookNodeRef) -> Value {
    json!({
        "id": node.id.to_string(),
        "node": node.node.as_ref().map(|n| json!({"id": n.id().to_string(), "type": n.type_str()})),
    })
}

async fn msg_json(msg: &MsgHandle) -> Value {
    message_to_bridge_json(&*msg.read().await)
}

async fn send_event_json(event: &SendEvent) -> Value {
    let mut source = node_json(&event.source);
    source["port"] = event.source_port.into();
    json!({
        "msg": msg_json(&event.msg).await,
        "msgRef": event.msg.handle_id(),
        "source": source,
        "destination": node_json(&event.destination),
        "cloneMessage": event.clone_message,
    })
}

/// The payload as JSON, for a runtime event.
async fn event_json(payload: &HookPayload) -> Option<Value> {
    Some(match payload {
        HookPayload::Send(events) => {
            let mut list = Vec::with_capacity(events.len());
            for event in events {
                list.push(send_event_json(event).await);
            }
            Value::Array(list)
        }
        HookPayload::Route(event) => send_event_json(event).await,
        HookPayload::Receive(event) => json!({
            "msg": msg_json(&event.msg).await,
            "msgRef": event.msg.handle_id(),
            "destination": node_json(&event.destination),
        }),
        HookPayload::Complete(event) => json!({
            "msg": msg_json(&event.msg).await,
            "msgRef": event.msg.handle_id(),
            "error": event.error,
            "node": node_json(&event.node),
        }),
        HookPayload::Other(_) => return None,
    })
}

/// Write the changes of the handler back into the message.
async fn write_msg(msg: &MsgHandle, before: &Value, after: &Value) -> PyResult<()> {
    if before.get("msg") != after.get("msg")
        && let Some(value) = after.get("msg")
    {
        let new_msg = Msg::deserialize(value.clone()).map_err(runtime_err)?;
        *msg.write().await = new_msg;
    }
    Ok(())
}

async fn write_back(payload: &mut HookPayload, before: &Value, after: &Value) -> PyResult<()> {
    match payload {
        HookPayload::Send(events) => {
            // shortcut: a handler cannot add or remove events of `onSend`; add it if a user needs it.
            for (i, event) in events.iter_mut().enumerate() {
                write_msg(&event.msg, &before[i], &after[i]).await?;
                event.clone_message = after[i]["cloneMessage"].as_bool().unwrap_or(event.clone_message);
            }
        }
        HookPayload::Route(event) => {
            write_msg(&event.msg, before, after).await?;
            event.clone_message = after["cloneMessage"].as_bool().unwrap_or(event.clone_message);
            if let Some(id) = after["destination"]["id"].as_str()
                && before["destination"]["id"].as_str() != Some(id)
            {
                event.destination.id = id.parse::<ElementId>().map_err(runtime_err)?;
            }
        }
        HookPayload::Receive(event) => write_msg(&event.msg, before, after).await?,
        HookPayload::Complete(event) => write_msg(&event.msg, before, after).await?,
        HookPayload::Other(_) => {}
    }
    Ok(())
}

/// What a handler gave: `None` goes on, `False` halts, any other value is an error.
fn outcome(value: &Bound<'_, PyAny>) -> anyhow::Result<HookFlow> {
    if value.is_none() {
        Ok(HookFlow::Continue)
    } else if value.cast::<PyBool>().is_ok_and(|b| !b.is_true()) {
        Ok(HookFlow::Halt)
    } else {
        Err(anyhow::anyhow!("{}", value.str().map(|s| s.to_string()).unwrap_or_default()))
    }
}

struct PyHook {
    cb: Py<PyAny>,
    with_done: bool,
    locals: Option<pyo3_async_runtimes::TaskLocals>,
}

impl PyHook {
    async fn call(&self, payload: &mut HookPayload) -> anyhow::Result<HookFlow> {
        let event = event_json(payload).await;
        let (sender, receiver) = tokio::sync::oneshot::channel::<anyhow::Result<HookFlow>>();
        let sender = Arc::new(Mutex::new(Some(sender)));
        // Call the handler: a result now, a coroutine to await, or a `done` to wait for.
        let (arg, called) = Python::attach(|py| -> PyResult<_> {
            let arg = match (&event, &*payload) {
                (Some(event), _) => json_value_to_py_object(py, event)?,
                (None, HookPayload::Other(data)) => data
                    .downcast_ref::<Py<PyAny>>()
                    .ok_or_else(|| runtime_err("the payload is not a Python object"))?
                    .clone_ref(py),
                (None, _) => unreachable!("only `Other` has no event"),
            };
            let called = if self.with_done {
                let done = PyCFunction::new_closure(py, None, None, move |args, _kwargs| -> PyResult<()> {
                    let result = match args.get_item(0) {
                        Ok(value) => outcome(&value),
                        Err(_) => Ok(HookFlow::Continue),
                    };
                    if let Some(sender) = sender.lock().expect("done lock").take() {
                        let _ = sender.send(result);
                    }
                    Ok(())
                })?;
                self.cb.call1(py, (arg.clone_ref(py), done)).map(|_| None)
            } else {
                self.cb.call1(py, (arg.clone_ref(py),)).map(Some)
            };
            let called = match called {
                Err(err) => Err(anyhow::anyhow!("{err}")),
                Ok(None) => Ok(None),
                Ok(Some(result)) => {
                    let result = result.into_bound(py);
                    if result.hasattr("__await__")? {
                        let future = match &self.locals {
                            Some(locals) => pyo3_async_runtimes::into_future_with_locals(locals, result)?,
                            None => return Err(runtime_err("an async hook needs a running event loop at `add`")),
                        };
                        Ok(Some(Err(future)))
                    } else {
                        Ok(Some(Ok(outcome_sync(&result))))
                    }
                }
            };
            Ok((arg, called))
        })?;
        let flow = match called {
            Err(err) => Err(err),
            Ok(None) => receiver.await.unwrap_or(Ok(HookFlow::Continue)),
            Ok(Some(Ok(flow))) => Ok(flow),
            Ok(Some(Err(future))) => match future.await {
                Ok(value) => Python::attach(|py| outcome(value.bind(py))),
                Err(err) => Err(anyhow::anyhow!("{err}")),
            },
        };
        if let Some(before) = &event {
            let after = Python::attach(|py| py_object_to_json_value(arg.bind(py)))?;
            write_back(payload, before, &after).await?;
        }
        flow
    }
}

/// A plain function: only `False` halts, as upstream `result === false`.
fn outcome_sync(value: &Bound<'_, PyAny>) -> HookFlow {
    if value.cast::<PyBool>().is_ok_and(|b| !b.is_true()) { HookFlow::Halt } else { HookFlow::Continue }
}

/// `hooks.add(hookId, callback)`.
#[pyfunction]
pub fn hooks_add(py: Python<'_>, hook_id: &str, callback: Py<PyAny>) -> PyResult<()> {
    let params = py.import("inspect")?.call_method1("signature", (callback.bind(py),))?.getattr("parameters")?.len()?;
    let hook = Arc::new(PyHook {
        cb: callback,
        with_done: params >= 2,
        locals: pyo3_async_runtimes::tokio::get_current_locals(py).ok(),
    });
    let cb: HookFn = Arc::new(move |payload| {
        let hook = hook.clone();
        Box::pin(async move { hook.call(payload).await })
    });
    hooks::add(hook_id, cb).map_err(runtime_err)
}

/// `hooks.remove(hookId)`.
#[pyfunction]
pub fn hooks_remove(hook_id: &str) -> PyResult<()> {
    hooks::remove(hook_id).map_err(runtime_err)
}

/// `hooks.has(hookId)`.
#[pyfunction]
pub fn hooks_has(hook_id: &str) -> bool {
    hooks::has(hook_id)
}

/// `hooks.clear()`.
#[pyfunction]
pub fn hooks_clear() {
    hooks::clear()
}

/// `hooks.trigger(hookId, payload)`, the promise API: `None` when the handlers went on, `False`
/// when one halted; a handler error raises a `RuntimeError` with its `hook` attribute.
#[pyfunction]
pub fn hooks_trigger<'py>(py: Python<'py>, hook_id: String, payload: Py<PyAny>) -> PyResult<Bound<'py, PyAny>> {
    pyo3_async_runtimes::tokio::future_into_py(py, async move {
        let mut payload = HookPayload::Other(Box::new(payload));
        let result = hooks::trigger(&hook_id, &mut payload).await;
        Python::attach(|py| match result {
            Ok(HookFlow::Continue) => Ok(py.None()),
            Ok(HookFlow::Halt) => Ok(PyBool::new(py, false).to_owned().into_any().unbind()),
            Err(err) => {
                let exc = runtime_err(&err);
                exc.value(py).setattr("hook", &err.hook)?;
                Err(exc)
            }
        })
    })
}
