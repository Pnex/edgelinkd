//! Nodes page: the node types compiled into the runtime (`GET /nodes`).
//! Read only: PNeX Flow links its nodes at build time (docs/architecture/palette.md).

use super::{LoadState, PageHeader};
use crate::api;
use crate::components::{icons, ui};
use dioxus::prelude::*;
use dioxus_i18n::t;

#[component]
pub fn Nodes() -> Element {
    let mut data = use_resource(api::nodes);
    let mut filter = use_signal(String::new);
    rsx! {
        PageHeader { title: t!("nodes-title"), subtitle: t!("nodes-subtitle"),
            button { class: ui::BTN_SECONDARY_SM, onclick: move |_| data.restart(),
                icons::RefreshCw { class: "h-4 w-4" }
                {t!("action-refresh")}
            }
        }
        match &*data.read() {
            None => rsx! {
                LoadState { error: None, on_retry: move |_| data.restart() }
            },
            Some(Err(e)) => rsx! {
                LoadState { error: Some(e.clone()), on_retry: move |_| data.restart() }
            },
            Some(Ok(sets)) => {
                let rows = rows(sets, &filter.read());
                rsx! {
                    div { class: "mb-4 flex items-center gap-4",
                        div { class: "relative w-80",
                            icons::Search { class: "pointer-events-none absolute left-3 top-2.5 h-4 w-4 text-slate" }
                            input {
                                class: "{ui::INPUT} pl-9",
                                r#type: "search",
                                placeholder: t!("nodes-filter"),
                                aria_label: t!("nodes-filter"),
                                value: "{filter}",
                                oninput: move |e| filter.set(e.value()),
                            }
                        }
                        span { class: "text-sm text-slate", {t!("nodes-count", count : rows.len())} }
                    }
                    if rows.is_empty() {
                        div { class: "{ui::PANEL} p-6 text-sm text-slate", {t!("nodes-empty")} }
                    } else {
                        div { class: "{ui::PANEL} overflow-hidden",
                            table { class: "w-full text-sm",
                                thead { class: "border-b border-line text-left text-slate",
                                    tr {
                                        th { class: "px-4 py-2 font-medium", {t!("nodes-col-type")} }
                                        th { class: "px-4 py-2 font-medium", {t!("nodes-col-module")} }
                                        th { class: "px-4 py-2 font-medium", {t!("nodes-col-version")} }
                                        th { class: "px-4 py-2 font-medium", {t!("nodes-col-state")} }
                                    }
                                }
                                tbody {
                                    for (ty , set) in rows {
                                        tr { key: "{set.id}/{ty}", class: "border-b border-line last:border-0",
                                            td { class: "px-4 py-2 font-mono text-xs text-ink", "{ty}" }
                                            td { class: "px-4 py-2 text-slate", "{set.module}" }
                                            td { class: "px-4 py-2 text-slate tabular-nums", {set.version.clone().unwrap_or_default()} }
                                            td { class: "px-4 py-2",
                                                ui::StateMark {
                                                    state: if set.enabled { ui::State::Ok } else { ui::State::Idle },
                                                    label: if set.enabled { t!("flows-enabled") } else { t!("flows-disabled") },
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One row per node type, sorted by type, kept when the filter matches the
/// type or the module (case-insensitive).
fn rows(sets: &[api::NodeSet], filter: &str) -> Vec<(String, api::NodeSet)> {
    let needle = filter.trim().to_lowercase();
    let mut out: Vec<(String, api::NodeSet)> = sets
        .iter()
        .flat_map(|s| s.types.iter().map(move |ty| (ty.clone(), s.clone())))
        .filter(|(ty, s)| {
            needle.is_empty() || ty.to_lowercase().contains(&needle) || s.module.to_lowercase().contains(&needle)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(module: &str, types: &[&str]) -> api::NodeSet {
        api::NodeSet {
            id: format!("{module}/x"),
            module: module.into(),
            version: None,
            types: types.iter().map(|t| t.to_string()).collect(),
            enabled: true,
        }
    }

    #[test]
    fn flattens_sorts_and_filters_types() {
        let sets = [set("node-red", &["switch", "inject"]), set("pnex-flow-nodes-cbor", &["cbor"])];
        let all: Vec<_> = rows(&sets, "").into_iter().map(|r| r.0).collect();
        assert_eq!(all, ["cbor", "inject", "switch"]);
        let cbor: Vec<_> = rows(&sets, "PNEX").into_iter().map(|r| r.0).collect();
        assert_eq!(cbor, ["cbor"]);
    }
}
