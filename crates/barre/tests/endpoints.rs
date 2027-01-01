//! An endpoint carried through `intercept::carry`, with a fake upstream
//! (plain HTTP, and HTTPS with a test authority) and a client that trusts
//! barre's authority: what is forwarded and how, what is refused and
//! logged, streaming, and a changed declaration taking effect at once.

use std::convert::Infallible;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use barre::ca::{self, Ca};
use barre::endpoints::Store;
use barre::intercept::{self, Carry, EndpointCarry};
use http_body_util::{BodyExt, Full};
use hyper::body::{Body, Bytes, Frame};
use hyper::header::{HeaderName, HeaderValue};
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use rustls::RootCertStore;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc};
use tokio_rustls::{TlsAcceptor, TlsConnector};

const NAME: &str = "local-llm.endpoint.internal";

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("barre-endpoints-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A body fed from a channel, so a test decides when each piece exists.
struct Chan(mpsc::Receiver<Bytes>);

impl Body for Chan {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0.poll_recv(cx).map(|b| b.map(|b| Ok(Frame::data(b))))
    }
}

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    uri: String,
    headers: hyper::HeaderMap,
    body: Vec<u8>,
}

struct Upstream {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    /// Let `/stream` send its second piece.
    gate: Arc<Notify>,
}

/// A fake model server. `tls` is the authority to present a certificate
/// for `llm.example` from, or plain HTTP.
async fn upstream(tls: Option<Arc<Ca>>) -> Upstream {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let gate = Arc::new(Notify::new());
    let (s, g) = (seen.clone(), gate.clone());
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let (seen, gate) = (s.clone(), g.clone());
            let acceptor = tls
                .as_ref()
                .map(|ca| TlsAcceptor::from(ca.server_config("llm.example").unwrap()));
            tokio::spawn(async move {
                let service =
                    hyper::service::service_fn(move |req: Request<hyper::body::Incoming>| {
                        let (seen, gate) = (seen.clone(), gate.clone());
                        async move {
                            let (parts, body) = req.into_parts();
                            let body = body.collect().await.unwrap().to_bytes().to_vec();
                            seen.lock().unwrap().push(Seen {
                                method: parts.method.to_string(),
                                uri: parts.uri.to_string(),
                                headers: parts.headers,
                                body,
                            });
                            if parts.uri.path() == "/v1/stream" {
                                let (tx, rx) = mpsc::channel(4);
                                tokio::spawn(async move {
                                    tx.send(Bytes::from("data: one\n\n")).await.unwrap();
                                    gate.notified().await;
                                    tx.send(Bytes::from("data: two\n\n")).await.unwrap();
                                });
                                return Ok::<_, Infallible>(Response::new(
                                    Chan(rx).map_err(|never| match never {}).boxed(),
                                ));
                            }
                            Ok(Response::new(
                                Full::new(Bytes::from("{\"ok\":true}"))
                                    .map_err(|never| match never {})
                                    .boxed(),
                            ))
                        }
                    });
                let http = hyper::server::conn::http1::Builder::new();
                match acceptor {
                    Some(a) => {
                        let tls = a.accept(stream).await.unwrap();
                        let _ = http.serve_connection(TokioIo::new(tls), service).await;
                    }
                    None => {
                        let _ = http.serve_connection(TokioIo::new(stream), service).await;
                    }
                }
            });
        }
    });
    Upstream { port, seen, gate }
}

const ALLOW: &str = r#"allow = ["POST /v1/chat/completions", "GET /v1/models", "GET /v1/stream"]"#;

fn declaration(url: &str, ca: Option<&std::path::Path>, extra: &str) -> String {
    let ca = ca.map(|p| format!("ca = {:?}\n", p)).unwrap_or_default();
    format!("[endpoints.local-llm]\nurl = \"{url}\"\n{ALLOW}\nmax_request_kib = 1\n{ca}{extra}\n")
}

type Sender = hyper::client::conn::http1::SendRequest<
    http_body_util::combinators::BoxBody<Bytes, Infallible>,
>;

struct Fixture {
    sender: Sender,
    log: Arc<Mutex<Vec<Value>>>,
    store: Arc<Store>,
    file: PathBuf,
    up: Upstream,
}

/// barre carrying a client's connection to a fake upstream, declared by
/// `toml(port)`. `scheme` is "http" or "https".
async fn fixture(
    name: &str,
    scheme: &str,
    toml: impl Fn(u16, &std::path::Path) -> String,
) -> Fixture {
    let dir = dir(name);
    ca::init(&dir).unwrap();
    let barre_ca = Ca::load(&dir).unwrap();
    let up_dir = dir.join("upstream");
    std::fs::create_dir_all(&up_dir).unwrap();
    ca::init(&up_dir).unwrap();
    let up_ca = Arc::new(Ca::load(&up_dir).unwrap());
    let up = upstream((scheme == "https").then(|| up_ca.clone())).await;

    let file = dir.join("endpoints.toml");
    std::fs::write(&file, toml(up.port, &up_dir.join("ca.crt"))).unwrap();
    let store = Arc::new(Store::new(file.clone()));
    let log = Arc::new(Mutex::new(Vec::new()));
    store.refresh(&|l| log.lock().unwrap().push(l));
    let connected = store.by_host(NAME).expect("declared");

    let (client_end, barre_end) = tokio::io::duplex(1 << 16);
    let upstream_tcp = TcpStream::connect(("127.0.0.1", up.port)).await.unwrap();
    {
        let (store, log) = (store.clone(), log.clone());
        let tls = barre_ca.server_config(NAME).unwrap();
        tokio::spawn(async move {
            let credential = || {
                Ok((
                    HeaderName::from_static("authorization"),
                    HeaderValue::from_static("Bearer the-real-key"),
                ))
            };
            let logger = |l: Value| log.lock().unwrap().push(l);
            let current = || store.by_host(NAME);
            intercept::carry(
                Carry {
                    name: NAME,
                    tls,
                    credential: &credential,
                    log: &logger,
                    handshake: Duration::from_secs(5),
                    idle: Duration::from_secs(30),
                    reconnect: &|| Box::pin(async { Err("not in this test".into()) }),
                    upstream_tls: None,
                    endpoint: Some(EndpointCarry {
                        connected,
                        current: &current,
                    }),
                },
                barre_end,
                Vec::new(),
                upstream_tcp,
            )
            .await
        });
    }

    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_file(dir.join("ca.crt")).unwrap())
        .unwrap();
    let client = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let tls = TlsConnector::from(Arc::new(client))
        .connect(ServerName::try_from(NAME).unwrap(), client_end)
        .await
        .unwrap();
    let (sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .unwrap();
    tokio::spawn(conn);
    Fixture {
        sender,
        log,
        store,
        file,
        up,
    }
}

fn plain_http(name: &str) -> impl Future<Output = Fixture> {
    fixture(name, "http", |port, _| {
        declaration(&format!("http://llm.example:{port}"), None, "")
    })
}

/// A request to the endpoint, with a body.
fn post(
    path: &str,
    body: &'static str,
) -> Request<http_body_util::combinators::BoxBody<Bytes, Infallible>> {
    Request::post(path)
        .header("host", NAME)
        .header("authorization", "Bearer placeholder-from-the-vm")
        .body(Full::new(Bytes::from(body)).boxed())
        .unwrap()
}

fn get(path: &str) -> Request<http_body_util::combinators::BoxBody<Bytes, Infallible>> {
    Request::get(path)
        .header("host", NAME)
        .body(Full::new(Bytes::new()).boxed())
        .unwrap()
}

fn refusals(f: &Fixture) -> Vec<Value> {
    f.log
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l["decision"] == "refuse")
        .cloned()
        .collect()
}

async fn forwarded_with_the_credential(f: &mut Fixture) {
    let resp = f
        .sender
        .send_request(post(
            "/v1/chat/completions?stream=false",
            "{\"model\":\"m\"}",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(
        resp.into_body().collect().await.unwrap().to_bytes(),
        "{\"ok\":true}"
    );
    let seen = f.up.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        (seen[0].method.as_str(), seen[0].uri.as_str()),
        ("POST", "/v1/chat/completions?stream=false")
    );
    assert_eq!(seen[0].body, b"{\"model\":\"m\"}");
    let auth: Vec<_> = seen[0].headers.get_all("authorization").iter().collect();
    assert_eq!(
        auth,
        ["Bearer the-real-key"],
        "the client's own header is gone"
    );
    assert_eq!(
        seen[0].headers["host"],
        format!("llm.example:{}", f.up.port).as_str(),
        "the upstream sees its own authority"
    );
    let log = f.log.lock().unwrap();
    let l = log.iter().find(|l| l["event"] == "request").unwrap();
    assert_eq!(
        (l["decision"].as_str(), l["status"].as_u64()),
        (Some("allow"), Some(200))
    );
    assert_eq!(l["endpoint"], "local-llm");
    assert!(!log.iter().any(|l| l.to_string().contains("the-real-key")));
}

#[tokio::test]
async fn an_allowed_request_is_forwarded_over_plain_http() {
    let mut f = plain_http("plain").await;
    forwarded_with_the_credential(&mut f).await;
}

#[tokio::test]
async fn an_allowed_request_is_forwarded_over_https_with_a_private_ca() {
    let mut f = fixture("tls", "https", |port, ca| {
        declaration(&format!("https://llm.example:{port}"), Some(ca), "")
    })
    .await;
    forwarded_with_the_credential(&mut f).await;
}

#[tokio::test]
async fn an_https_upstream_with_another_ca_is_refused() {
    // Declared without its ca: the public roots don't know the test one.
    let mut f = fixture("tls-untrusted", "https", |port, _| {
        declaration(&format!("https://llm.example:{port}"), None, "")
    })
    .await;
    let r = f
        .sender
        .send_request(post("/v1/chat/completions", "{}"))
        .await;
    assert!(r.map(|r| r.status() != 200).unwrap_or(true));
    assert!(f.up.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_streamed_response_arrives_in_pieces() {
    let mut f = plain_http("stream").await;
    let resp = f.sender.send_request(get("/v1/stream")).await.unwrap();
    assert_eq!(resp.status(), 200);
    let mut body = resp.into_body();
    let first = tokio::time::timeout(Duration::from_secs(5), body.frame())
        .await
        .expect("the first piece before the second exists")
        .unwrap()
        .unwrap();
    assert_eq!(first.into_data().unwrap(), "data: one\n\n");
    f.up.gate.notify_one();
    let second = tokio::time::timeout(Duration::from_secs(5), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(second.into_data().unwrap(), "data: two\n\n");
    assert!(body.frame().await.is_none());
}

#[tokio::test]
async fn a_method_or_path_not_on_the_list_is_403_and_logged() {
    let mut f = plain_http("refuse").await;
    let tries = [
        get("/props"),
        get("/v1/chat/completions"),
        post("/v1/models", "{}"),
        get("/v1/models/../props"),
        post("/v1/chat/completions/extra", "{}"),
    ];
    for req in tries {
        let what = format!("{} {}", req.method(), req.uri());
        let resp = f.sender.send_request(req).await.unwrap();
        assert_eq!(resp.status(), 403, "{what}");
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        assert!(
            String::from_utf8_lossy(&body).starts_with("barre: "),
            "{what}"
        );
    }
    assert!(
        f.up.seen.lock().unwrap().is_empty(),
        "nothing reached the upstream"
    );
    let refused = refusals(&f);
    assert_eq!(refused.len(), 5);
    assert!(
        refused
            .iter()
            .all(|l| l["status"] == 403 && l["reason"].is_string())
    );
    assert_eq!(refused[0]["path"], "/props");
    // The query isn't part of the match.
    assert_eq!(
        f.sender
            .send_request(get("/v1/models?x=/props"))
            .await
            .unwrap()
            .status(),
        200
    );
}

#[tokio::test]
async fn a_request_for_another_host_is_refused() {
    let mut f = plain_http("host").await;
    let mut req = get("/v1/models");
    req.headers_mut()
        .insert("host", HeaderValue::from_static("other.endpoint.internal"));
    assert_eq!(f.sender.send_request(req).await.unwrap().status(), 421);
    assert!(f.up.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_oversized_body_is_refused() {
    let mut f = plain_http("size").await;
    // Declared: max_request_kib = 1.
    let big = "x".repeat(1025);
    let req = Request::post("/v1/chat/completions")
        .header("host", NAME)
        .body(Full::new(Bytes::from(big.clone())).boxed())
        .unwrap();
    let resp = f.sender.send_request(req).await.unwrap();
    assert_eq!(resp.status(), 413);
    assert!(f.up.seen.lock().unwrap().is_empty());

    // Just within the limit passes.
    let ok = Request::post("/v1/chat/completions")
        .header("host", NAME)
        .body(Full::new(Bytes::from(big[..1024].to_string())).boxed())
        .unwrap();
    assert_eq!(f.sender.send_request(ok).await.unwrap().status(), 200);
    assert_eq!(refusals(&f).len(), 1);
}

#[tokio::test]
async fn an_oversized_chunked_body_is_cut_off_and_refused() {
    let mut f = plain_http("chunked").await;
    let (tx, rx) = mpsc::channel(4);
    let req = Request::post("/v1/chat/completions")
        .header("host", NAME)
        .body(Chan(rx).boxed())
        .unwrap();
    tokio::spawn(async move {
        for _ in 0..3 {
            if tx.send(Bytes::from(vec![b'x'; 512])).await.is_err() {
                return;
            }
        }
    });
    let resp = f.sender.send_request(req).await.unwrap();
    assert_eq!(resp.status(), 413);
    assert!(refusals(&f).iter().any(|l| l["status"] == 413));
}

#[tokio::test]
async fn changing_the_file_takes_effect_without_a_restart() {
    let mut f = plain_http("reload").await;
    assert_eq!(
        f.sender
            .send_request(get("/v1/other"))
            .await
            .unwrap()
            .status(),
        403
    );

    // More allowed: applies on the open connection.
    let text = std::fs::read_to_string(&f.file).unwrap();
    std::fs::write(
        &f.file,
        text.replace(
            "\"GET /v1/models\"",
            "\"GET /v1/models\", \"GET /v1/other\"",
        ),
    )
    .unwrap();
    let log = f.log.clone();
    f.store.refresh(&|l| log.lock().unwrap().push(l));
    assert_eq!(
        f.sender
            .send_request(get("/v1/other"))
            .await
            .unwrap()
            .status(),
        200
    );

    // A bad file keeps the last good one, and says why.
    std::fs::write(&f.file, "[endpoints.local-llm\n").unwrap();
    f.store.refresh(&|l| log.lock().unwrap().push(l));
    assert_eq!(
        f.sender
            .send_request(get("/v1/other"))
            .await
            .unwrap()
            .status(),
        200
    );
    assert!(
        f.log
            .lock()
            .unwrap()
            .iter()
            .any(|l| l["event"] == "endpoints" && l["decision"] == "ignore")
    );

    // Less allowed.
    std::fs::write(&f.file, text).unwrap();
    f.store.refresh(&|l| log.lock().unwrap().push(l));
    assert_eq!(
        f.sender
            .send_request(get("/v1/other"))
            .await
            .unwrap()
            .status(),
        403
    );

    // Pointed elsewhere: this connection was made for the old place.
    std::fs::write(&f.file, text_with_port(&f.file, 1)).unwrap();
    f.store.refresh(&|l| log.lock().unwrap().push(l));
    assert_eq!(
        f.sender
            .send_request(get("/v1/models"))
            .await
            .unwrap()
            .status(),
        502
    );

    // Gone.
    std::fs::write(&f.file, "").unwrap();
    f.store.refresh(&|l| log.lock().unwrap().push(l));
    assert_eq!(
        f.sender
            .send_request(get("/v1/models"))
            .await
            .unwrap()
            .status(),
        403
    );
}

fn text_with_port(file: &std::path::Path, port: u16) -> String {
    let text = std::fs::read_to_string(file).unwrap();
    let start = text.find("llm.example:").unwrap() + "llm.example:".len();
    let end = start + text[start..].find('"').unwrap();
    format!("{}{port}{}", &text[..start], &text[end..])
}
