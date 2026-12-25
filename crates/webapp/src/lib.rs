//! The web app's server: the human's view of the agents, read only, over
//! the viewer sockets of regisseur, mime and barre (docs/design/web-app.md).
//! One hyper service, a match on method and path, and one check that every
//! request passes first.

pub mod api;
pub mod assets;
pub mod barres;
pub mod config;
pub mod egress;
pub mod guard;
pub mod metrics;
pub mod session;
pub mod sse;
pub mod upstream;

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use hyper::body::{Body as HttpBody, Bytes, Frame, Incoming, SizeHint};
use hyper::header::{self, HeaderValue};
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, mpsc};

use barres::Barres;
use config::Config;
use guard::Guard;
use session::Sessions;
use upstream::Upstream;

/// What a response holds: bytes known in full, or a stream of them.
pub enum Body {
    Full(Option<Bytes>),
    Stream(mpsc::Receiver<Bytes>),
}

impl HttpBody for Body {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut() {
            Body::Full(bytes) => Poll::Ready(bytes.take().map(|b| Ok(Frame::data(b)))),
            Body::Stream(rx) => rx.poll_recv(cx).map(|b| b.map(|b| Ok(Frame::data(b)))),
        }
    }

    fn is_end_stream(&self) -> bool {
        matches!(self, Body::Full(None))
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            Body::Full(b) => SizeHint::with_exact(b.as_ref().map_or(0, |b| b.len() as u64)),
            Body::Stream(_) => SizeHint::default(),
        }
    }
}

pub type Resp = Response<Body>;

/// One instance: its regisseur, its mime and what is built from their records.
pub struct Instance {
    pub name: String,
    pub regisseur: Upstream,
    pub mime: Upstream,
    /// The dashboard's numbers, built from the instance's records (and barre's
    /// lines for its VMs).
    pub metrics: metrics::Metrics,
}

impl Instance {
    pub fn new(
        name: &str,
        regisseur: impl Into<std::path::PathBuf>,
        mime: impl Into<std::path::PathBuf>,
    ) -> Instance {
        Instance {
            name: name.to_string(),
            regisseur: Upstream::new("regisseur", regisseur),
            mime: Upstream::new("mime", mime),
            metrics: metrics::Metrics::new(),
        }
    }
}

pub struct App {
    pub guard: Guard,
    /// The host's instances, in the order the page lists them; one at least.
    pub instances: Vec<Instance>,
    /// barre is shared: its lines are filtered to an instance's VMs. One viewer
    /// per host of the pool.
    pub barres: Barres,
    /// The CSRF tokens made since this process started.
    pub sessions: Sessions,
    /// The embedded front end, as `(url path, bytes)`.
    pub assets: &'static [(&'static str, &'static [u8])],
    /// How long a stream waits before it asks a tool's socket again.
    pub retry: Duration,
}

impl App {
    pub fn instance(&self, name: &str) -> Option<&Instance> {
        self.instances.iter().find(|i| i.name == name)
    }

    pub fn new(config: &Config) -> App {
        App {
            guard: Guard::new(config.listen, &config.allowed_hosts),
            instances: config
                .instances
                .iter()
                .map(|i| Instance::new(&i.name, &i.regisseur_socket, &i.mime_socket))
                .collect(),
            barres: Barres::from_config(config),
            sessions: Sessions::new(session::TTL),
            assets: assets::EMBEDDED,
            retry: Duration::from_secs(2),
        }
    }
}

pub fn json_response(status: StatusCode, body: &Value) -> Resp {
    let mut r = Response::new(Body::Full(Some(Bytes::from(
        serde_json::to_vec(body).unwrap_or_default(),
    ))));
    *r.status_mut() = status;
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    r
}

pub fn error_response(status: StatusCode, message: &str) -> Resp {
    json_response(status, &json!({ "error": message }))
}

/// One request: the check first, then the route; every response, a refusal
/// too, carries the security headers.
pub async fn handle(
    app: &Arc<App>,
    method: &hyper::Method,
    uri: &hyper::Uri,
    headers: &hyper::HeaderMap,
    body: Result<Bytes, StatusCode>,
) -> Resp {
    let mut response = match app.guard.check(method, headers) {
        Err(refusal) => error_response(StatusCode::FORBIDDEN, refusal.reason()),
        Ok(()) => api::route(app, method, uri, headers, body).await,
    };
    guard::add_security_headers(response.headers_mut());
    // No CORS header is ever sent; the other end of what the check refuses.
    debug_assert!(
        !response
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
    // The journal's line per request.
    eprintln!(
        "webapp: {method} {} {}",
        uri.path(),
        response.status().as_u16()
    );
    response
}

/// The most a request's body may be: a write is a ticket of up to 64 KiB of text, JSON-encoded.
pub const BODY_LIMIT: usize = 160 << 10;

/// A request's body, up to [`BODY_LIMIT`]; past it, the status to refuse with.
async fn read_body(mut body: Incoming, headers: &hyper::HeaderMap) -> Result<Bytes, StatusCode> {
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if declared.is_some_and(|n| n > BODY_LIMIT) {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let mut out = Vec::new();
    while let Some(frame) = std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
        let frame = frame.map_err(|_| StatusCode::BAD_REQUEST)?;
        if let Some(data) = frame.data_ref() {
            if out.len() + data.len() > BODY_LIMIT {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            out.extend_from_slice(data);
        }
    }
    Ok(Bytes::from(out))
}

/// The most connections served at once.
const CONNECTIONS: usize = 256;

pub async fn serve(listener: TcpListener, app: Arc<App>) {
    let permits = Arc::new(Semaphore::new(CONNECTIONS));
    loop {
        let Ok(permit) = permits.clone().acquire_owned().await else {
            return;
        };
        let stream = match listener.accept().await {
            // No µVM is served, whatever the firewall and the unit let through.
            Ok((_, peer)) if config::in_vm_network(peer.ip()) => {
                eprintln!("webapp: refused a connection from the µVM network, {peer}");
                continue;
            }
            Ok((stream, _)) => stream,
            Err(e) => {
                eprintln!("webapp: accept: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let app = app.clone();
        tokio::spawn(async move {
            let service = service_fn(move |req: Request<Incoming>| {
                let app = app.clone();
                async move {
                    let (parts, body) = req.into_parts();
                    let body = if parts.method == hyper::Method::POST {
                        read_body(body, &parts.headers).await
                    } else {
                        Ok(Bytes::new())
                    };
                    Ok::<_, Infallible>(
                        handle(&app, &parts.method, &parts.uri, &parts.headers, body).await,
                    )
                }
            });
            let conn = hyper::server::conn::http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(10))
                .serve_connection(TokioIo::new(stream), service);
            if let Err(e) = conn.await {
                eprintln!("webapp: connection: {e}");
            }
            drop(permit);
        });
    }
}
