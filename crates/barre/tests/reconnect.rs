//! A carried connection whose upstream closes: the next request gets a new
//! upstream connection, a refused reconnect is a 502 that closes the
//! client's connection, and a request already being sent isn't resent.

use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use barre::ca::{self, Ca};
use barre::endpoints::Store;
use barre::intercept::{self, Carry, EndpointCarry};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::header::{HeaderName, HeaderValue};
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};

type Sender = hyper::client::conn::http1::SendRequest<
    http_body_util::combinators::BoxBody<Bytes, Infallible>,
>;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Close the connection after each response.
    CloseAfterResponse,
    /// Read the request's head, then drop the connection.
    DieMidRequest,
    /// Close the first connection as soon as it's accepted, unread; serve
    /// the others.
    CloseFirstUnread,
}

struct Fixture {
    sender: Sender,
    log: Arc<Mutex<Vec<Value>>>,
    /// Upstream connections accepted.
    connections: Arc<AtomicUsize>,
    /// Requests the upstream read in full.
    served: Arc<AtomicUsize>,
    /// Stops the upstream listening: later connects are refused.
    stop: tokio::sync::watch::Sender<bool>,
    carried: tokio::task::JoinHandle<String>,
}

fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("barre-reconnect-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn roots(ca: &std::path::Path) -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_file(ca.join("ca.crt")).unwrap())
        .unwrap();
    roots
}

/// `endpoint`: carry for the endpoint `local-llm.endpoint.internal` over
/// plain HTTP; otherwise for `api.example.com` over TLS from a test CA.
async fn fixture(name: &str, endpoint: bool, mode: Mode) -> Fixture {
    let host = if endpoint {
        "local-llm.endpoint.internal"
    } else {
        "api.example.com"
    };
    let dir = dir(name);
    ca::init(&dir).unwrap();
    let barre_ca = Ca::load(&dir).unwrap();
    let up_dir = dir.join("upstream");
    std::fs::create_dir_all(&up_dir).unwrap();
    ca::init(&up_dir).unwrap();
    let up_ca = Ca::load(&up_dir).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(AtomicUsize::new(0));
    let served = Arc::new(AtomicUsize::new(0));
    let (stop, mut stopped) = tokio::sync::watch::channel(false);
    let acceptor = (!endpoint).then(|| TlsAcceptor::from(up_ca.server_config(host).unwrap()));
    {
        let (connections, served) = (connections.clone(), served.clone());
        tokio::spawn(async move {
            loop {
                let stream = tokio::select! {
                    _ = stopped.changed() => return, // drops the listener
                    a = listener.accept() => a.unwrap().0,
                };
                let earlier = connections.fetch_add(1, Ordering::SeqCst);
                if mode == Mode::CloseFirstUnread && earlier == 0 {
                    drop(stream);
                    continue;
                }
                let (served, acceptor) = (served.clone(), acceptor.clone());
                tokio::spawn(async move {
                    let service =
                        hyper::service::service_fn(move |req: Request<hyper::body::Incoming>| {
                            let served = served.clone();
                            async move {
                                if mode == Mode::DieMidRequest {
                                    // Never answers: the connection is dropped
                                    // by the serve task ending below.
                                    futures_pending().await;
                                }
                                let _ = req.into_body().collect().await;
                                served.fetch_add(1, Ordering::SeqCst);
                                Ok::<_, Infallible>(Response::new(Full::new(Bytes::from("ok"))))
                            }
                        });
                    let mut http = hyper::server::conn::http1::Builder::new();
                    http.keep_alive(false);
                    let serve = async {
                        match acceptor {
                            Some(a) => {
                                let tls = a.accept(stream).await.unwrap();
                                let _ = http.serve_connection(TokioIo::new(tls), service).await;
                            }
                            None => {
                                let _ = http.serve_connection(TokioIo::new(stream), service).await;
                            }
                        }
                    };
                    if mode == Mode::DieMidRequest {
                        let _ = tokio::time::timeout(Duration::from_millis(200), serve).await;
                    } else {
                        serve.await;
                    }
                });
            }
        });
    }

    let log = Arc::new(Mutex::new(Vec::new()));
    let store_file = dir.join("endpoints.toml");
    std::fs::write(
        &store_file,
        format!(
            "[endpoints.local-llm]\nurl = \"http://127.0.0.1:{port}\"\nallow = [\"POST /v1/x\"]\nmax_request_kib = 1\n"
        ),
    )
    .unwrap();
    let store = Arc::new(Store::new(store_file));
    store.refresh(&|_| {});
    let connected = store.by_host(host);
    assert_eq!(connected.is_some(), endpoint);

    let (client_end, barre_end) = tokio::io::duplex(1 << 16);
    let first = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let carried = {
        let log = log.clone();
        let tls = barre_ca.server_config(host).unwrap();
        let upstream_tls = (!endpoint).then(|| {
            let mut c = ClientConfig::builder()
                .with_root_certificates(roots(&up_dir))
                .with_no_client_auth();
            c.alpn_protocols = vec![b"http/1.1".to_vec()];
            Arc::new(c)
        });
        tokio::spawn(async move {
            let credential = || {
                Ok((
                    HeaderName::from_static("authorization"),
                    HeaderValue::from_static("Bearer real"),
                ))
            };
            let logger = |l: Value| log.lock().unwrap().push(l);
            let current = || store.by_host(host);
            let reconnect = || -> intercept::Reconnect<'_> {
                Box::pin(async move {
                    TcpStream::connect(("127.0.0.1", port))
                        .await
                        .map_err(|e| format!("connecting: {e}"))
                })
            };
            intercept::carry(
                Carry {
                    name: host,
                    tls,
                    credential: &credential,
                    log: &logger,
                    handshake: Duration::from_secs(5),
                    idle: Duration::from_secs(30),
                    reconnect: &reconnect,
                    upstream_tls,
                    endpoint: connected.map(|connected| EndpointCarry {
                        connected,
                        current: &current,
                    }),
                },
                barre_end,
                Vec::new(),
                first,
            )
            .await
        })
    };

    let client = ClientConfig::builder()
        .with_root_certificates(roots(&dir))
        .with_no_client_auth();
    let tls = TlsConnector::from(Arc::new(client))
        .connect(ServerName::try_from(host).unwrap(), client_end)
        .await
        .unwrap();
    let (sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .unwrap();
    tokio::spawn(conn);
    Fixture {
        sender,
        log,
        connections,
        served,
        stop,
        carried,
    }
}

async fn futures_pending() {
    std::future::pending::<()>().await
}

fn post(host: &str) -> Request<http_body_util::combinators::BoxBody<Bytes, Infallible>> {
    Request::post("/v1/x")
        .header("host", host)
        .body(Full::new(Bytes::from("{}")).boxed())
        .unwrap()
}

fn reconnects(f: &Fixture) -> usize {
    f.log
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l["event"] == "reconnect" && l["reason"] == "upstream reconnected")
        .count()
}

async fn three_requests(endpoint: bool, name: &str) {
    let host = if endpoint {
        "local-llm.endpoint.internal"
    } else {
        "api.example.com"
    };
    let mut f = fixture(name, endpoint, Mode::CloseAfterResponse).await;
    for i in 0..3 {
        if i == 2 {
            // An idle pause: the upstream has long since closed.
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        f.sender.ready().await.unwrap();
        let resp = f.sender.send_request(post(host)).await.unwrap();
        assert_eq!(resp.status(), 200, "request {i}");
        assert_eq!(resp.into_body().collect().await.unwrap().to_bytes(), "ok");
    }
    assert_eq!(f.served.load(Ordering::SeqCst), 3);
    assert_eq!(f.connections.load(Ordering::SeqCst), 3);
    assert_eq!(reconnects(&f), 2);
}

#[tokio::test]
async fn an_endpoint_reconnects_after_the_upstream_closes() {
    three_requests(true, "endpoint").await;
}

#[tokio::test]
async fn a_credentialed_name_reconnects_after_the_upstream_closes() {
    three_requests(false, "name").await;
}

#[tokio::test]
async fn a_refused_reconnect_is_502_and_closes_the_client() {
    let mut f = fixture("refused", false, Mode::CloseAfterResponse).await;
    let resp = f
        .sender
        .send_request(post("api.example.com"))
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    resp.into_body().collect().await.unwrap();
    f.stop.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    f.sender.ready().await.unwrap();
    let resp = f
        .sender
        .send_request(post("api.example.com"))
        .await
        .unwrap();
    assert_eq!(resp.status(), 502);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body).contains("reconnecting"));
    // The client connection is closed: barre's side ends.
    let why = tokio::time::timeout(Duration::from_secs(5), &mut f.carried)
        .await
        .expect("the client connection closed")
        .unwrap();
    assert_eq!(why, "done");
    assert_eq!(reconnects(&f), 0);
}

#[tokio::test]
async fn a_request_being_sent_when_the_upstream_dies_isnt_resent() {
    let mut f = fixture("mid", true, Mode::DieMidRequest).await;
    let resp = f
        .sender
        .send_request(post("local-llm.endpoint.internal"))
        .await
        .unwrap();
    assert_eq!(resp.status(), 502);
    assert_eq!(f.connections.load(Ordering::SeqCst), 1, "no second try");
    assert_eq!(f.served.load(Ordering::SeqCst), 0);
    assert_eq!(reconnects(&f), 0);
}

#[tokio::test]
async fn an_upstream_closed_before_the_request_is_read_is_reconnected_once() {
    let mut f = fixture("unread", true, Mode::CloseFirstUnread).await;
    // Sent at once: barre's ready() may pass just before the close lands.
    let resp = f
        .sender
        .send_request(post("local-llm.endpoint.internal"))
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.into_body().collect().await.unwrap().to_bytes(), "ok");
    assert_eq!(f.connections.load(Ordering::SeqCst), 2, "one reconnect");
    assert_eq!(f.served.load(Ordering::SeqCst), 1);
    assert_eq!(reconnects(&f), 1);
}
