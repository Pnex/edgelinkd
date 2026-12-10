use rquickjs::{Ctx, Result, Value, class::Trace};

use crate::runtime::js::util;

#[derive(Clone, Trace, Default)]
#[rquickjs::class(frozen)]
pub(super) struct PnexFlowClass {}

unsafe impl<'js> rquickjs::JsLifetime<'js> for PnexFlowClass {
    type Changed<'to> = PnexFlowClass;
}

#[allow(non_snake_case)]
#[rquickjs::methods]
impl<'js> PnexFlowClass {
    /// Deep clone a JS object
    #[qjs(rename = "deepClone")]
    fn deep_clone(&self, obj: Value<'js>, ctx: Ctx<'js>) -> Result<Value<'js>> {
        util::deep_clone(ctx, obj)
    }
}
