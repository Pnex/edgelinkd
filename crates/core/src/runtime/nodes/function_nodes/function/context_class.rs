use rquickjs::{Array, Ctx, Exception, IntoJs, Value, class::Trace, prelude::*};

use crate::runtime::context::Context as RedContext;
use crate::utils::async_util::SyncWaitableFuture;

use super::{UndefinableVariant, Variant};

/// The native side of a context object. The prelude wraps it in the object of Node-RED's
/// `createContext` (argument forms, callbacks, key checks), which user code sees.
#[derive(Clone, Trace)]
#[rquickjs::class(frozen)]
pub(super) struct ContextClass {
    #[qjs(skip_trace)]
    pub red_ctx: RedContext,
}

unsafe impl<'js> rquickjs::JsLifetime<'js> for ContextClass {
    type Changed<'to> = ContextClass;
}

fn store_name(store: Opt<Value<'_>>) -> rquickjs::Result<Option<String>> {
    match store.0 {
        Some(value) if value.is_string() => Ok(Some(value.get()?)),
        _ => Ok(None),
    }
}

fn throw(ctx: &Ctx<'_>, err: anyhow::Error) -> rquickjs::Error {
    Exception::throw_message(ctx, &err.to_string())
}

/// A JavaScript value to store: `undefined` is `None`, which deletes the key.
fn to_value(value: Value<'_>) -> rquickjs::Result<Option<Variant>> {
    if value.is_undefined() { Ok(None) } else { Ok(Some(value.get()?)) }
}

#[allow(non_snake_case)]
#[rquickjs::methods]
impl ContextClass {
    #[qjs(skip)]
    pub fn new(red_ctx: RedContext) -> Self {
        ContextClass { red_ctx }
    }

    /// `get(key)` or `get([keys])`, in one store. Throws on a store error.
    #[qjs(rename = "__get")]
    pub fn get<'js>(self, keys: Value<'js>, store: Opt<Value<'js>>, ctx: Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        let store = store_name(store)?;
        if keys.is_array() {
            let keys: Vec<String> = keys.get()?;
            let values = async move { self.red_ctx.get_values(&keys, store.as_deref()).await }
                .wait()
                .map_err(|e| throw(&ctx, e))?;
            let array = Array::new(ctx.clone())?;
            for (index, value) in values.into_iter().enumerate() {
                array.set(index, UndefinableVariant(value).into_js(&ctx)?)?;
            }
            Ok(array.into_value())
        } else {
            let key: String = keys.get()?;
            let value = async move { self.red_ctx.get_value(&key, store.as_deref(), &[]).await }
                .wait()
                .map_err(|e| throw(&ctx, e))?;
            UndefinableVariant(value).into_js(&ctx)
        }
    }

    /// `set(key, value)` or `set([keys], [values])`, in one store. Throws on a store error.
    #[qjs(rename = "__set")]
    pub fn set<'js>(
        self,
        keys: Value<'js>,
        value: Value<'js>,
        store: Opt<Value<'js>>,
        ctx: Ctx<'js>,
    ) -> rquickjs::Result<()> {
        let store = store_name(store)?;
        if keys.is_array() {
            let keys: Vec<String> = keys.get()?;
            // Node-RED `memory.js`: a value that is not an array is the value of the first key.
            let values = match value.as_array() {
                Some(array) => array.iter::<Value>().map(|v| to_value(v?)).collect::<rquickjs::Result<Vec<_>>>()?,
                None => vec![to_value(value)?],
            };
            async move { self.red_ctx.set_values(&keys, &values, store.as_deref()).await }
                .wait()
                .map_err(|e| throw(&ctx, e))
        } else {
            let key: String = keys.get()?;
            let value = to_value(value)?;
            async move { self.red_ctx.set_value(&key, value, store.as_deref(), &[]).await }
                .wait()
                .map_err(|e| throw(&ctx, e))
        }
    }

    /// `keys()`, in one store. Throws on a store error.
    #[qjs(rename = "__keys")]
    pub fn keys<'js>(self, store: Opt<Value<'js>>, ctx: Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        let store = store_name(store)?;
        let keys = async move { self.red_ctx.keys_of(store.as_deref()).await }.wait().map_err(|e| throw(&ctx, e))?;
        keys.into_js(&ctx)
    }

    /// `functionGlobalContext`, for the global context.
    #[qjs(rename = "__seed")]
    pub fn seed<'js>(self, ctx: Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        UndefinableVariant(self.red_ctx.seed()).into_js(&ctx)
    }
}
