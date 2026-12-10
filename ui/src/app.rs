//! Routes of the application UI. Static routes only, as in pnex-rust.

// The `Routable` derive emits code after an infallible parse; rustc flags it.
#![allow(unreachable_code)]

use crate::pages::{Flows, Nodes, NotFound, shell::Shell};
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Routable)]
#[rustfmt::skip]
pub enum Route {
    #[layout(Shell)]
        #[route("/")]
        Flows {},

        #[route("/nodes")]
        Nodes {},
    #[end_layout]

    #[route("/:..segments")]
    NotFound { segments: Vec<String> },
}
