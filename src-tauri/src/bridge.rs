//! HTTP bridge on localhost:4789 for the Figma plugin (and optional browser access).
//! Keeps 100% compatibility with the legacy Node bridge routes:
//! - `GET  /api/tasks`
//! - `POST /api/figma-bundle?taskId=...`
//! - every other `/api/...` route handled by `router::handle`
//! - `GET  /api/tasks/:id/files/*rel` serves task files
//! - `GET  /api/events` Server-Sent Events stream

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::Router;
use serde_json::{json, Value};
use tower_http::cors::{AllowOrigin, Any, CorsLayer};

use crate::state::AppState;

fn is_trusted_local_origin(origin: &str) -> bool {
    let low = origin.trim().to_ascii_lowercase();
    low.starts_with("http://localhost")
        || low.starts_with("http://127.0.0.1")
        || low.starts_with("http://[::1]")
        || low.starts_with("tauri://")
        || low.starts_with("https://tauri.localhost")
}

fn is_figma_or_null_origin(origin: &str) -> bool {
    let low = origin.trim().to_ascii_lowercase();
    low == "null" || low.starts_with("https://www.figma.com")
}

fn is_allowed_bridge_origin(origin: &HeaderValue) -> bool {
    let Ok(s) = origin.to_str() else {
        return false;
    };
    is_trusted_local_origin(s) || is_figma_or_null_origin(s)
}

fn is_figma_origin_allowed_route(method: &Method, path: &str) -> bool {
    (*method == Method::GET && (path == "/api/health" || path == "/api/tasks" || path == "/api/events"))
        || (*method == Method::POST && path == "/api/figma-bundle")
}

pub async fn start(state: Arc<AppState>) {
    let port = state.bridge_port;
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|origin, _| is_allowed_bridge_origin(origin)))
        .allow_methods(Any)
        .allow_headers(Any);

    let app = Router::new()
        .route("/api/events", get(sse_handler))
        .route("/api/tasks/{task_id}/files/{*rel}", get(file_handler))
        .route("/api/{*rest}", any(api_handler))
        .route("/", get(root_handler))
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(cors)
        .layer(axum::middleware::from_fn(private_network_header))
        .with_state(state.clone());

    let v4 = tokio::net::TcpListener::bind(("127.0.0.1", port)).await;
    let v6 = tokio::net::TcpListener::bind(("::1", port)).await;

    let mut handles = Vec::new();
    let mut v4_ok = false;
    let mut bind_err = String::new();
    match v4 {
        Ok(listener) => {
            v4_ok = true;
            let router = app.clone();
            handles.push(tokio::spawn(async move {
                if let Err(e) = axum::serve(listener, router).await {
                    eprintln!("[bridge] IPv4 server error: {e}");
                }
            }));
        }
        Err(e) => {
            bind_err = format!("Cổng 127.0.0.1:{port} đang bị chiếm ({e})");
            eprintln!("[bridge] cannot bind 127.0.0.1:{port}: {e}");
        }
    }
    match v6 {
        Ok(listener) => {
            let router = app.clone();
            handles.push(tokio::spawn(async move {
                if let Err(e) = axum::serve(listener, router).await {
                    eprintln!("[bridge] IPv6 server error: {e}");
                }
            }));
        }
        Err(e) => {
            eprintln!("[bridge] cannot bind [::1]:{port}: {e}");
        }
    }

    if !v4_ok {
        for h in handles {
            h.abort();
        }
        state.bridge_online.store(false, Ordering::Relaxed);
        state.set_bridge_error(bind_err.clone());
        state.broadcast("bridge-status", json!({ "online": false, "port": port, "error": bind_err }));
        return;
    }

    state.set_bridge_error(String::new());
    state.bridge_online.store(true, Ordering::Relaxed);
    state.broadcast("bridge-status", json!({ "online": true, "port": port, "error": "" }));
    for h in handles {
        let _ = h.await;
    }
    state.bridge_online.store(false, Ordering::Relaxed);
    state.broadcast("bridge-status", json!({ "online": false, "port": port, "error": "Bridge stopped" }));
}

async fn private_network_header(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut().insert(
        "Access-Control-Allow-Private-Network",
        HeaderValue::from_static("true"),
    );
    res
}

async fn root_handler() -> impl IntoResponse {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "Kounter bridge is running.",
    )
}

async fn api_handler(
    State(state): State<Arc<AppState>>,
    method: Method,
    uri: Uri,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = urlencoding::decode(uri.path())
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| uri.path().to_string());
    if let Some(origin_hdr) = headers.get(header::ORIGIN) {
        let Ok(origin_str) = origin_hdr.to_str() else {
            return json_response(403, json!({ "ok": false, "error": "Invalid Origin header" }));
        };
        if is_figma_or_null_origin(origin_str) {
            if !is_figma_origin_allowed_route(&method, &path) {
                return json_response(
                    403,
                    json!({ "ok": false, "error": "Origin not permitted for this endpoint" }),
                );
            }
        } else if !is_trusted_local_origin(origin_str) {
            return json_response(
                403,
                json!({ "ok": false, "error": "Origin not permitted" }),
            );
        }
    }
    let body_json: Value = if method == Method::GET || body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => {
                return json_response(400, json!({ "ok": false, "error": format!("Invalid JSON: {e}") }));
            }
        }
    };
    let resp = crate::router::handle(state, method.as_str(), &path, &query, body_json).await;
    json_response(resp.status, resp.data)
}

async fn file_handler(
    State(state): State<Arc<AppState>>,
    Path((task_id, rel)): Path<(String, String)>,
) -> Response {
    match crate::tasks::resolve_task_file_path(&state, &task_id, &rel) {
        Some(full) => match tokio::fs::read(&full).await {
            Ok(bytes) => {
                let mime = mime_guess::from_path(&full).first_or_octet_stream();
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, mime.essence_str())
                    .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
                    .body(Body::from(bytes))
                    .unwrap()
            }
            Err(_) => (StatusCode::NOT_FOUND, "Not found").into_response(),
        },
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}

async fn sse_handler(State(state): State<Arc<AppState>>) -> Response {
    let mut rx = state.events.subscribe();
    let mut term_rx = state.terminal_events.subscribe();
    let stream = async_stream(move |tx| async move {
        let _ = tx.send(Ok::<_, Infallible>(Bytes::from("event: connected\ndata: {}\n\n"))).await;
        let mut ping = tokio::time::interval(std::time::Duration::from_secs(25));
        ping.tick().await;
        loop {
            tokio::select! {
                _ = tx.closed() => break,
                _ = ping.tick() => {
                    if tx.send(Ok(Bytes::from(": keep-alive\n\n"))).await.is_err() {
                        break;
                    }
                }
                ev = rx.recv() => {
                    match ev {
                        Ok((event, data)) => {
                            let data_str = serde_json::to_string(&data).unwrap_or_else(|_| "null".into());
                            let chunk = format!("event: {event}\ndata: {data_str}\n\n");
                            if tx.send(Ok(Bytes::from(chunk))).await.is_err() {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
                tev = term_rx.recv() => {
                    match tev {
                        Ok((event, data)) => {
                            let data_str = serde_json::to_string(&data).unwrap_or_else(|_| "null".into());
                            let chunk = format!("event: {event}\ndata: {data_str}\n\n");
                            if tx.send(Ok(Bytes::from(chunk))).await.is_err() {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
            }
        }
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::CONNECTION, "keep-alive")
        .body(Body::from_stream(stream))
        .unwrap()
}

/// Minimal channel-backed stream helper (avoids pulling in async-stream).
fn async_stream<F, Fut>(f: F) -> tokio_stream_shim::ReceiverStream
where
    F: FnOnce(tokio::sync::mpsc::Sender<Result<Bytes, Infallible>>) -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let (tx, rx) = tokio::sync::mpsc::channel(256);
    tokio::spawn(f(tx));
    tokio_stream_shim::ReceiverStream { rx }
}

mod tokio_stream_shim {
    use std::convert::Infallible;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use axum::body::Bytes;

    pub struct ReceiverStream {
        pub rx: tokio::sync::mpsc::Receiver<Result<Bytes, Infallible>>,
    }

    impl futures_core_shim::Stream for ReceiverStream {
        type Item = Result<Bytes, Infallible>;
        fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            self.rx.poll_recv(cx)
        }
    }

    pub mod futures_core_shim {
        pub use futures_core::Stream;
    }
}

fn json_response(status: u16, data: Value) -> Response {
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    Response::builder()
        .status(code)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .body(Body::from(data.to_string()))
        .unwrap()
}

