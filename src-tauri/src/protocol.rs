//! Custom URI schemes (ADR-0007). Handlers answer asynchronously from Tauri's
//! blocking pool: `cl-frame` long-polls the frame slot (up to 2 requests in
//! flight from the UI), `cl-media` may generate a thumbnail/waveform on first
//! request.

use cl_app::App;
use std::sync::Arc;
use std::time::Duration;
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Manager, UriSchemeContext, UriSchemeResponder, Wry};

/// How long a frame request waits before answering 204 (the UI re-polls).
const LONG_POLL: Duration = Duration::from_millis(500);

fn reply(status: StatusCode, mime: &str, body: Vec<u8>, cache: bool) -> Response<Vec<u8>> {
    let b = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        // The page origin (tauri://localhost) differs from the scheme's.
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, if cache { "max-age=600" } else { "no-store" });
    b.body(body).unwrap_or_else(|_| Response::new(Vec::new()))
}

fn query_u64(req: &Request<Vec<u8>>, key: &str) -> Option<u64> {
    req.uri().query()?.split('&').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
}

fn core(ctx: &UriSchemeContext<'_, Wry>) -> Option<Arc<App>> {
    ctx.app_handle().try_state::<Arc<App>>().map(|s| s.inner().clone())
}

/// `cl-frame://localhost/next?after=<seq>` → the next CLF1 packet or 204.
pub fn frame(ctx: UriSchemeContext<'_, Wry>, req: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let Some(app) = core(&ctx) else {
        responder.respond(reply(StatusCode::SERVICE_UNAVAILABLE, "text/plain", Vec::new(), false));
        return;
    };
    let after = query_u64(&req, "after").unwrap_or(0);
    tauri::async_runtime::spawn_blocking(move || {
        let res = match app.next_frame(after, LONG_POLL) {
            Some(p) => reply(StatusCode::OK, "application/octet-stream", p.bytes.clone(), false),
            None => reply(StatusCode::NO_CONTENT, "application/octet-stream", Vec::new(), false),
        };
        responder.respond(res);
    });
}

/// `cl-media://localhost/<poster|thumb|wave>/…` → derived media bytes.
pub fn media(ctx: UriSchemeContext<'_, Wry>, req: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let Some(app) = core(&ctx) else {
        responder.respond(reply(StatusCode::SERVICE_UNAVAILABLE, "text/plain", Vec::new(), false));
        return;
    };
    let path = req.uri().path().to_owned();
    let rel = path.trim_start_matches('/');
    let cache = !rel.starts_with("cover/") && !rel.starts_with("frame/");
    tauri::async_runtime::spawn_blocking(move || {
        let res = match app.read_media(&path) {
            Ok(r) => reply(StatusCode::OK, r.mime, r.bytes, cache),
            Err(e) => reply(StatusCode::NOT_FOUND, "text/plain", e.to_string().into_bytes(), false),
        };
        responder.respond(res);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_after() {
        let req = Request::builder().uri("cl-frame://localhost/next?x=1&after=42").body(Vec::new()).unwrap_or_default();
        assert_eq!(query_u64(&req, "after"), Some(42));
        let req = Request::builder().uri("cl-frame://localhost/next").body(Vec::new()).unwrap_or_default();
        assert_eq!(query_u64(&req, "after"), None);
    }
}
