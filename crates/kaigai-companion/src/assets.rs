//! The built companion PWA, embedded at compile time.

use axum::{
    http::{HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web/companion/build"]
#[allow_missing = true]
struct Assets;

const IMMUTABLE_PREFIX: &str = "_app/immutable/";
const INDEX: &str = "index.html";

pub async fn serve(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { INDEX } else { path };
    if let Some(response) = file_response(path) {
        return response;
    }
    // Client-side routes fall back to the app shell; missing files stay 404.
    if is_file_path(path) {
        return StatusCode::NOT_FOUND.into_response();
    }
    file_response(INDEX).unwrap_or_else(|| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Companion app is not built. Run: pnpm --dir web/companion build",
        )
            .into_response()
    })
}

fn file_response(path: &str) -> Option<Response> {
    let file = Assets::get(path)?;
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut response = file.data.into_owned().into_response();
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(mime.as_ref()) {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control(path)),
    );
    Some(response)
}

fn is_file_path(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .is_some_and(|name| name.contains('.'))
}

fn cache_control(path: &str) -> &'static str {
    if path.starts_with(IMMUTABLE_PREFIX) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hashed_assets_are_cached_forever() {
        assert_eq!(
            cache_control("_app/immutable/chunks/a.js"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(cache_control("index.html"), "no-cache");
        assert_eq!(cache_control("_app/version.json"), "no-cache");
    }

    #[test]
    fn dotted_last_segment_is_a_file() {
        assert!(is_file_path("_app/x.js"));
        assert!(!is_file_path("settings"));
        assert!(!is_file_path("a.b/settings"));
    }
}
