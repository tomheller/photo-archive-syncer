//! The same app in a browser on the local network: `http://<this computer>:<port>`.
//!
//! The page is the built frontend, embedded in the binary. It talks to the same Rust commands through
//! `POST /api/invoke/<name>` (see web_dispatch.rs), gets progress through `GET /api/events` (server-sent events),
//! and loads photos from `/media/<id>` and `/thumb/<size>/<id>`. There is no login: it is meant for a trusted home
//! network and only runs while the switch in Settings is on and the app is open.

use crate::commands::{self, AppState};
use crate::{db, web_dispatch};
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rust_embed::RustEmbed;
use serde::Serialize;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Mutex;
use tauri::{AppHandle, Listener, Manager, State as TState};
use tokio::sync::{broadcast, oneshot};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

#[derive(RustEmbed)]
#[folder = "../build"]
#[allow_missing = true]
struct Assets;

pub const DEFAULT_PORT: u16 = 8787;
const EVENTS: [&str; 3] = ["job-progress", "devices-changed", "takeout-changed"];

struct Running {
    stop: oneshot::Sender<()>,
    listeners: Vec<tauri::EventId>,
    port: u16,
}

#[derive(Default)]
pub struct WebServer {
    running: Mutex<Option<Running>>,
    error: Mutex<Option<String>>,
}

#[derive(Clone)]
struct Ctx {
    app: AppHandle,
    events: broadcast::Sender<(String, String)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebStatus {
    pub enabled: bool,
    pub port: u16,
    /// Addresses to type into a phone's browser.
    pub urls: Vec<String>,
    /// The first address as a QR code (SVG, dark on white so any phone camera reads it).
    pub qr: Option<String>,
    pub error: Option<String>,
}

/// This computer's address on the local network, found without sending anything: connecting a UDP socket only picks a route.
fn lan_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

fn setting(app: &AppHandle, key: &str) -> Option<String> {
    db::get_setting(&app.state::<AppState>().reader.lock().unwrap(), key).ok().flatten()
}

fn status(app: &AppHandle) -> WebStatus {
    let w = app.state::<WebServer>();
    let port = w.running.lock().unwrap().as_ref().map(|r| r.port).or_else(|| setting(app, "web_port").and_then(|p| p.parse().ok())).unwrap_or(DEFAULT_PORT);
    let enabled = w.running.lock().unwrap().is_some();
    let urls = if enabled { lan_ip().map(|ip| vec![format!("http://{ip}:{port}")]).unwrap_or_default() } else { vec![] };
    let error = w.error.lock().unwrap().clone();
    let qr = urls.first().and_then(|u| qrcode::QrCode::new(u.as_bytes()).ok()).map(|c| c.render::<qrcode::render::svg::Color>().min_dimensions(176, 176).quiet_zone(true).dark_color(qrcode::render::svg::Color("#000000")).light_color(qrcode::render::svg::Color("#ffffff")).build());
    WebStatus { enabled, port, urls, qr, error }
}

/// Start at launch if it was left on.
pub fn autostart(app: &AppHandle) {
    if setting(app, "web_enabled").as_deref() == Some("1") {
        let port = setting(app, "web_port").and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
        if let Err(e) = start(app, port) {
            *app.state::<WebServer>().error.lock().unwrap() = Some(e);
        }
    }
}

fn start(app: &AppHandle, port: u16) -> Result<(), String> {
    let w = app.state::<WebServer>();
    if w.running.lock().unwrap().is_some() {
        return Ok(());
    }
    let listener = std::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))).map_err(|e| format!("Port {port} is not available ({e}). Try another one."))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let (tx, _) = broadcast::channel(64);
    let listeners = EVENTS
        .iter()
        .map(|name| {
            let (tx, name) = (tx.clone(), name.to_string());
            app.listen_any(name.clone(), move |e| { let _ = tx.send((name.clone(), e.payload().to_string())); })
        })
        .collect();
    let ctx = Ctx { app: app.clone(), events: tx };
    let router = Router::new()
        .route("/api/ping", get(|| async { "ok" }))
        .route("/api/invoke/{name}", post(invoke))
        .route("/api/events", get(events))
        .route("/media/{id}", get(media))
        .route("/media/{id}/web", get(media_web))
        .route("/thumb/{size}/{id}", get(thumb))
        .route("/export", post(export))
        .fallback(static_file)
        .layer(axum::middleware::from_fn(guard))
        .with_state(ctx);
    let (stop, stopped) = oneshot::channel();
    tauri::async_runtime::spawn(async move {
        let Ok(l) = tokio::net::TcpListener::from_std(listener) else { return };
        let _ = axum::serve(l, router).with_graceful_shutdown(async { let _ = stopped.await; }).await;
    });
    *w.running.lock().unwrap() = Some(Running { stop, listeners, port });
    *w.error.lock().unwrap() = None;
    Ok(())
}

fn stop(app: &AppHandle) {
    let w = app.state::<WebServer>();
    let taken = w.running.lock().unwrap().take();
    if let Some(r) = taken {
        let _ = r.stop.send(());
        for id in r.listeners { app.unlisten(id); }
    }
}

#[tauri::command(async)]
pub fn web_status(app: AppHandle) -> WebStatus {
    status(&app)
}

#[tauri::command(async)]
pub fn web_set(enabled: bool, port: Option<u16>, app: AppHandle, state: TState<AppState>) -> Result<WebStatus, String> {
    let port = port.filter(|p| *p >= 1024).unwrap_or_else(|| status(&app).port);
    {
        let conn = state.reader.lock().unwrap();
        db::set_setting(&conn, "web_port", &port.to_string()).map_err(|e| e.to_string())?;
        db::set_setting(&conn, "web_enabled", if enabled { "1" } else { "0" }).map_err(|e| e.to_string())?;
    }
    stop(&app);
    if enabled {
        if let Err(e) = start(&app, port) {
            *app.state::<WebServer>().error.lock().unwrap() = Some(e.clone());
            let _ = db::set_setting(&state.reader.lock().unwrap(), "web_enabled", "0");
            return Err(e);
        }
    }
    Ok(status(&app))
}

/// There is no login, so a request must come from a page this server sent, or from no page at all. Otherwise any website open
/// in a browser on this network could delete photos through it. `Host` is checked too: a hostile site can point its own name
/// at this computer (DNS rebinding), and then looks like the same origin.
fn from_here(host: Option<&str>, origin: Option<&str>) -> bool {
    let Some(host) = host.map(str::to_ascii_lowercase) else { return false };
    let name = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    // An address, a bare computer name, or a name under an ending that only exists on local networks.
    let local = name.parse::<IpAddr>().is_ok()
        || (!name.is_empty() && !name.contains('.'))
        || [".localhost", ".local", ".lan", ".home", ".internal", ".home.arpa", ".fritz.box"].iter().any(|s| name.ends_with(s));
    local && origin.is_none_or(|o| o.to_ascii_lowercase().strip_prefix("http://") == Some(host.as_str()))
}

async fn guard(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let ok = {
        let get = |h: header::HeaderName| req.headers().get(h).map(|v| v.to_str().unwrap_or("?"));
        from_here(get(header::HOST), get(header::ORIGIN))
    };
    if ok {
        next.run(req).await
    } else {
        (StatusCode::FORBIDDEN, "Open the library at the address shown in Settings, under Web access.").into_response()
    }
}

async fn invoke(State(ctx): State<Ctx>, Path(name): Path<String>, body: axum::body::Bytes) -> Response {
    // No body at all means no arguments.
    let args = if body.is_empty() { serde_json::json!({}) } else { match serde_json::from_slice(&body) { Ok(v) => v, Err(e) => return (StatusCode::BAD_REQUEST, format!("bad arguments: {e}")).into_response() } };
    match web_dispatch::dispatch(&ctx.app, &name, args).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

/// Browser download of a zip: the page posts a form with one field, `payload` = {"ids"?, "filter"?, "name"}.
async fn export(State(ctx): State<Ctx>, body: axum::body::Bytes) -> Response {
    fn decode(s: &str) -> String {
        let b = s.as_bytes();
        let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
        while i < b.len() {
            match b[i] {
                b'+' => out.push(b' '),
                b'%' if i + 2 < b.len() && std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()).is_some() => {
                    out.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap(), 16).unwrap());
                    i += 2;
                }
                c => out.push(c),
            }
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    let Some(payload) = text.split('&').find_map(|kv| kv.strip_prefix("payload=")).map(decode) else { return (StatusCode::BAD_REQUEST, "missing payload").into_response() };
    #[derive(serde::Deserialize)]
    struct Req { ids: Option<Vec<i64>>, filter: Option<crate::query::Filter>, name: Option<String> }
    let Ok(req) = serde_json::from_str::<Req>(&payload) else { return (StatusCode::BAD_REQUEST, "bad payload").into_response() };
    let app = ctx.app.clone();
    let name = crate::export::zip_name(req.name.as_deref().unwrap_or("Photos"));
    let built = tauri::async_runtime::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
        let state = app.state::<AppState>();
        // Its own connection: a large zip takes minutes, and the shared one would block the whole app for that long.
        let conn = db::open_reader(&state.db_path).map_err(|e| e.to_string())?;
        let ids = crate::export::resolve_ids(&conn, req.ids, req.filter.as_ref()).map_err(|e| e.to_string())?;
        if ids.is_empty() { return Err("Nothing to export.".into()); }
        let library = state.library.lock().unwrap().clone();
        let tmp = std::env::temp_dir().join(format!("pas-export-{}-{}.zip", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
        let file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        match crate::export::write_zip(&conn, &library, &ids, std::io::BufWriter::new(file), &std::sync::atomic::AtomicBool::new(false), &mut |_, _| {}) {
            Ok(_) => Ok(tmp),
            Err(e) => { let _ = std::fs::remove_file(&tmp); Err(format!("{e:#}")) } // e.g. the disk is full
        }
    }).await;
    let tmp = match built { Ok(Ok(p)) => p, Ok(Err(e)) => return (StatusCode::BAD_REQUEST, e).into_response(), Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    let Ok(file) = tokio::fs::File::open(&tmp).await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let _ = std::fs::remove_file(&tmp); // the open handle keeps the data readable until the download ends (unix)
    let disp = format!("attachment; filename=\"{}\"; filename*=UTF-8''{}", name.replace('"', ""), name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>());
    Response::builder().header(header::CONTENT_TYPE, "application/zip").header(header::CONTENT_LENGTH, len).header(header::CONTENT_DISPOSITION, disp)
        .body(Body::from_stream(tokio_util::io::ReaderStream::new(file))).unwrap()
}

async fn events(State(ctx): State<Ctx>) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let s = BroadcastStream::new(ctx.events.subscribe()).filter_map(|m| m.ok()).map(|(name, payload)| Ok(Event::default().event(name).data(payload)));
    Sse::new(s).keep_alive(KeepAlive::default())
}

fn into_axum(r: tauri::http::Response<Vec<u8>>) -> Response {
    let (parts, body) = r.into_parts();
    Response::from_parts(parts, Body::from(body))
}

async fn media(State(ctx): State<Ctx>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).map(String::from);
    if range.is_none() {
        let found = tauri::async_runtime::spawn_blocking(move || commands::media_file(&ctx.app, &id)).await.ok().flatten();
        let Some((file, len, mime)) = found else { return StatusCode::NOT_FOUND.into_response() };
        return Response::builder().header(header::CONTENT_TYPE, mime).header(header::CONTENT_LENGTH, len).header(header::ACCEPT_RANGES, "bytes")
            .body(Body::from_stream(tokio_util::io::ReaderStream::new(tokio::fs::File::from_std(file)))).unwrap();
    }
    let r = tauri::async_runtime::spawn_blocking(move || commands::media_response(&ctx.app, &id, range.as_deref())).await;
    r.map(into_axum).unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// The converted copy of a video (`video_prepare` makes it).
async fn media_web(State(ctx): State<Ctx>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    media(State(ctx), Path(format!("{id}/web")), headers).await
}

async fn thumb(State(ctx): State<Ctx>, Path((size, id)): Path<(String, String)>) -> Response {
    let r = tauri::async_runtime::spawn_blocking(move || commands::thumb_response(&ctx.app, &format!("{size}/{id}"))).await;
    r.map(|r| { let mut r = into_axum(r); r.headers_mut().insert(header::CACHE_CONTROL, "public, max-age=86400".parse().unwrap()); r }).unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// The built frontend. Unknown paths without a file extension get the app shell, as in a single-page app.
async fn static_file(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let file = Assets::get(path);
    let (file, name) = match file {
        Some(f) => (f, path),
        None if !path.rsplit('/').next().unwrap_or("").contains('.') => match Assets::get("index.html") { Some(f) => (f, "index.html"), None => return not_built() },
        None => return StatusCode::NOT_FOUND.into_response(),
    };
    let mime = mime_guess::from_path(name).first_or_octet_stream();
    let mut data = file.data.into_owned();
    if name.ends_with("index.html") {
        // Tells the page it has a backend even though it is not inside the desktop window.
        let html = String::from_utf8_lossy(&data).replacen("<head>", "<head><script>window.__PAS_WEB__=true</script>", 1);
        data = html.into_bytes();
    }
    let cache = if name.starts_with("_app/immutable/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    ([(header::CONTENT_TYPE, mime.to_string()), (header::CACHE_CONTROL, cache.to_string())], data).into_response()
}

fn not_built() -> Response {
    (StatusCode::SERVICE_UNAVAILABLE, "The web version has not been built into this copy of the app (run `npm run build` first).").into_response()
}

#[cfg(test)]
mod tests {
    use super::from_here;

    #[test]
    fn only_pages_from_this_server_may_call_it() {
        // the app's own page, by address or by name, and tools that send no Origin
        assert!(from_here(Some("192.168.1.5:8787"), Some("http://192.168.1.5:8787")));
        assert!(from_here(Some("tower.local:8787"), Some("http://Tower.local:8787")));
        assert!(from_here(Some("tower:8787"), None) && from_here(Some("[::1]:8787"), Some("http://[::1]:8787")));
        // another website, a sandboxed page, another port on this computer
        assert!(!from_here(Some("192.168.1.5:8787"), Some("https://evil.example")));
        assert!(!from_here(Some("192.168.1.5:8787"), Some("null")));
        assert!(!from_here(Some("192.168.1.5:8787"), Some("http://192.168.1.5:3000")));
        // DNS rebinding: a public name that points here
        assert!(!from_here(Some("evil.example:8787"), Some("http://evil.example:8787")));
        assert!(!from_here(None, None));
    }
}
