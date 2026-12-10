use axum::response::IntoResponse;
use pnex_flow_web::handlers::about::{about_markdown, get_about};

#[test]
fn about_markdown_identifies_pnex_flow_and_preserves_attributions() {
    let about = about_markdown();

    for required in [
        "PNeX Flow",
        "Wei Li",
        "github.com/oldrev/edgelinkd",
        "not affiliated",
        "oldrev@gmail.com",
        "OpenJS Foundation",
        "Apache License, Version 2.0",
        "Node-RED changelog",
    ] {
        assert!(about.contains(required), "about text is missing {required:?}");
    }
}

#[tokio::test]
async fn about_handler_serves_markdown_content_type() {
    let response = get_about().await.into_response();

    assert_eq!(
        response.headers().get("content-type").and_then(|value| value.to_str().ok()),
        Some("text/markdown; charset=utf-8")
    );
}
