//! The web UI assets, compiled into the binary.
//!
//! Keeping the three files in `web/` and embedding them with `include_str!`
//! means a released `scribble-server.exe` is genuinely standalone: there is no
//! `static/` folder to ship or lose.

use axum::http::header;
use axum::response::{IntoResponse, Response};

pub const INDEX_HTML: &str = include_str!("web/index.html");
pub const APP_JS: &str = include_str!("web/app.js");
pub const STYLES_CSS: &str = include_str!("web/styles.css");

fn asset(body: &'static str, content_type: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            // The binary is the source of truth: never serve a stale page after an upgrade.
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

pub async fn index() -> Response {
    asset(INDEX_HTML, "text/html; charset=utf-8")
}

pub async fn app_js() -> Response {
    asset(APP_JS, "text/javascript; charset=utf-8")
}

pub async fn styles_css() -> Response {
    asset(STYLES_CSS, "text/css; charset=utf-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_references_the_embedded_assets() {
        assert!(INDEX_HTML.contains("/app.js"));
        assert!(INDEX_HTML.contains("/styles.css"));
    }

    #[test]
    fn ui_exposes_the_settings_the_api_reads() {
        for id in [
            "lang-mode",
            "model-key",
            "prompt",
            "max-words",
            "fix-bidi",
            "transcribe",
            "transcript",
            "player",
        ] {
            assert!(
                INDEX_HTML.contains(&format!("id=\"{id}\"")),
                "index.html is missing #{id}"
            );
        }
    }

    #[test]
    fn app_calls_the_job_and_export_endpoints() {
        assert!(APP_JS.contains("/api/status"));
        assert!(APP_JS.contains("/api/jobs"));
        assert!(APP_JS.contains("/api/export/"));
    }
}
