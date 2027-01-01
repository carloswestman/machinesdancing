//! The server against fake viewer sockets and a raw HTTP client, so each
//! request's Host and Origin are whatever the test says.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UnixListener};
use webapp::App;
use webapp::barres::Barres;
use webapp::guard::Guard;
use webapp::session::Sessions;
use webapp::upstream::Upstream;

// ---- Fake tools ----

/// What a fake socket does with a request: reply with these lines and hang
/// up, or reply and then hold the connection open, as `follow` does.
enum Reply {
    Lines(Vec<Value>),
    Stream(Vec<Value>),
}

type Handler = Arc<dyn Fn(Value) -> Reply + Send + Sync>;

fn dir(name: &str) -> PathBuf {
    // Two tests with one name would share a directory, and so each other's fake sockets.
    static USED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut used = USED.lock().unwrap();
    assert!(
        !used.iter().any(|n| n == name),
        "two tests use the name {name:?}"
    );
    used.push(name.to_string());
    let d = std::env::temp_dir().join(format!("webapp-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn fake(path: &Path, handler: impl Fn(Value) -> Reply + Send + Sync + 'static) {
    let listener = UnixListener::bind(path).unwrap();
    let handler: Handler = Arc::new(handler);
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let handler = handler.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut read = BufReader::new(read);
                let mut line = String::new();
                read.read_line(&mut line).await.unwrap();
                let (lines, hold) = match handler(serde_json::from_str(&line).unwrap()) {
                    Reply::Lines(l) => (l, false),
                    Reply::Stream(l) => (l, true),
                };
                for l in lines {
                    write.write_all(format!("{l}\n").as_bytes()).await.unwrap();
                }
                if hold {
                    // Until the client goes.
                    let _ = read.read_line(&mut String::new()).await;
                }
            });
        }
    });
}

/// A `follow` over `lines`, which have ids: the ones after `after`.
fn follow(req: &Value, lines: &[Value]) -> Reply {
    let after = req["after"].as_str().unwrap_or("");
    let mut out = vec![json!({"ok": true})];
    out.extend(
        lines
            .iter()
            .filter(|l| l["id"].as_str().unwrap() > after)
            .cloned(),
    );
    Reply::Stream(out)
}

// ---- The app, and a client ----

struct Server {
    addr: String,
    app_dir: PathBuf,
}

async fn start(name: &str, assets: &'static [(&'static str, &'static [u8])]) -> Server {
    start_with(name, assets, webapp::session::TTL).await
}

async fn start_with(
    name: &str,
    assets: &'static [(&'static str, &'static [u8])],
    ttl: Duration,
) -> Server {
    start_full(name, assets, ttl, false).await
}

/// With the metrics' reader running, as `webapp serve` has it.
async fn start_with_metrics(name: &str) -> Server {
    start_full(name, &[], webapp::session::TTL, true).await
}

async fn start_full(
    name: &str,
    assets: &'static [(&'static str, &'static [u8])],
    ttl: Duration,
    metrics: bool,
) -> Server {
    start_instances(name, &["main"], assets, ttl, metrics).await
}

/// Two instances, `a` and `b`, each on a pair of fake sockets.
async fn start_two(name: &str, metrics: bool) -> Server {
    start_instances(name, &["a", "b"], &[], webapp::session::TTL, metrics).await
}

async fn start_instances(
    name: &str,
    instances: &[&str],
    assets: &'static [(&'static str, &'static [u8])],
    ttl: Duration,
    metrics: bool,
) -> Server {
    start_instances_replying(name, instances, assets, ttl, metrics, None).await
}

async fn start_instances_replying(
    name: &str,
    instances: &[&str],
    assets: &'static [(&'static str, &'static [u8])],
    ttl: Duration,
    metrics: bool,
    reply: Option<Duration>,
) -> Server {
    let d = dir(name);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = App {
        guard: Guard::new(addr, &["webapp.test".to_string()]),
        instances: instances
            .iter()
            .map(|i| {
                let mut inst = webapp::Instance::new(
                    i,
                    d.join(format!("{i}-regisseur.sock")),
                    d.join(format!("{i}-mime.sock")),
                );
                if let Some(r) = reply {
                    inst.regisseur = inst.regisseur.with_reply_timeout(r);
                    inst.mime = inst.mime.with_reply_timeout(r);
                }
                inst
            })
            .collect(),
        barres: Barres::home_only(Upstream::new("barre", d.join("barre.sock"))),
        sessions: Sessions::new(ttl),
        assets,
        retry: Duration::from_millis(50),
    };
    let app = Arc::new(app);
    if metrics {
        tokio::spawn(webapp::metrics::run(app.clone()));
    }
    tokio::spawn(webapp::serve(listener, app));
    Server {
        addr: addr.to_string(),
        app_dir: d,
    }
}

impl Server {
    /// A tool's socket: the one instance's, or barre's.
    fn sock(&self, tool: &str) -> PathBuf {
        self.instance_sock("main", tool)
    }

    fn instance_sock(&self, instance: &str, tool: &str) -> PathBuf {
        match tool {
            "barre" => self.app_dir.join("barre.sock"),
            _ => self.app_dir.join(format!("{instance}-{tool}.sock")),
        }
    }

    /// A request with the Host of the server, and these extra headers.
    async fn get(&self, path: &str, headers: &[(&str, &str)]) -> Response {
        self.request("GET", path, Some(&self.addr), headers).await
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        host: Option<&str>,
        headers: &[(&str, &str)],
    ) -> Response {
        let mut s = TcpStream::connect(&self.addr).await.unwrap();
        let mut req = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
        if let Some(h) = host {
            req += &format!("Host: {h}\r\n");
        }
        for (k, v) in headers {
            req += &format!("{k}: {v}\r\n");
        }
        req += "\r\n";
        s.write_all(req.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        Response::parse(&String::from_utf8(raw).unwrap())
    }

    /// An open stream: the status and headers read, the events to come.
    async fn stream(&self, path: &str, headers: &[(&str, &str)]) -> Events {
        let mut s = TcpStream::connect(&self.addr).await.unwrap();
        let mut req = format!("GET {path} HTTP/1.1\r\nHost: {}\r\n", self.addr);
        for (k, v) in headers {
            req += &format!("{k}: {v}\r\n");
        }
        req += "\r\n";
        s.write_all(req.as_bytes()).await.unwrap();
        let mut reader = BufReader::new(s);
        let mut head = String::new();
        loop {
            let mut l = String::new();
            reader.read_line(&mut l).await.unwrap();
            if l == "\r\n" {
                break;
            }
            head += &l;
        }
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(
            head.to_lowercase()
                .contains("content-type: text/event-stream"),
            "{head}"
        );
        Events { reader }
    }
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Response {
    fn parse(raw: &str) -> Response {
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        let mut lines = head.lines();
        let status = lines
            .next()
            .unwrap()
            .split(' ')
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let headers = lines
            .map(|l| {
                let (k, v) = l.split_once(": ").unwrap();
                (k.to_lowercase(), v.to_string())
            })
            .collect();
        Response {
            status,
            headers,
            body: body.to_string(),
        }
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.body))
    }

    fn assert_security_headers(&self) {
        let csp = self.header("content-security-policy").expect("a CSP");
        for d in [
            "default-src 'self'",
            "frame-ancestors 'none'",
            "base-uri 'none'",
            "form-action 'none'",
        ] {
            assert!(csp.contains(d), "{csp}");
        }
        assert!(!csp.contains("unsafe"), "{csp}");
        assert_eq!(self.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(self.header("referrer-policy"), Some("no-referrer"));
        assert_eq!(self.header("x-frame-options"), Some("DENY"));
        assert!(
            self.headers
                .iter()
                .all(|(k, _)| !k.starts_with("access-control-")),
            "CORS"
        );
    }
}

struct Events {
    reader: BufReader<TcpStream>,
}

#[derive(Debug)]
struct Event {
    id: Option<String>,
    name: Option<String>,
    data: Value,
}

impl Events {
    /// The next event that isn't a comment or the retry advice.
    async fn next(&mut self) -> Event {
        let (mut id, mut name, mut data) = (None, None, None);
        loop {
            let mut l = String::new();
            let n = tokio::time::timeout(Duration::from_secs(5), self.reader.read_line(&mut l))
                .await
                .expect("an event in time")
                .unwrap();
            assert!(n > 0, "the stream ended");
            // Chunked encoding puts sizes between lines; they carry no `:`.
            let l = l.trim_end();
            if l.is_empty() {
                if let Some(data) = data.take() {
                    return Event { id, name, data };
                }
            } else if let Some(v) = l.strip_prefix("id: ") {
                id = Some(v.to_string());
            } else if let Some(v) = l.strip_prefix("event: ") {
                name = Some(v.to_string());
            } else if let Some(v) = l.strip_prefix("data: ") {
                data = Some(serde_json::from_str(v).unwrap());
            }
        }
    }
}

// ---- Host, Origin and the headers ----

#[tokio::test]
async fn a_wrong_host_is_refused_and_the_response_still_has_its_headers() {
    let s = start("host", &[]).await;
    for host in ["evil.example", "evil.example:1", "127.0.0.1", "webapp.test"] {
        let r = s.request("GET", "/api/tickets", Some(host), &[]).await;
        assert_eq!(r.status, 403, "{host}");
        r.assert_security_headers();
    }
    let r = s.request("GET", "/", None, &[]).await;
    assert_eq!(r.status, 403, "no Host at all");
    // The configured name and the address are answered to.
    let port = s.addr.rsplit(':').next().unwrap();
    let named = format!("webapp.test:{port}");
    assert_eq!(s.request("GET", "/", Some(&named), &[]).await.status, 200);
    assert_eq!(s.get("/", &[]).await.status, 200);
}

#[tokio::test]
async fn a_foreign_origin_is_refused() {
    let s = start("origin", &[]).await;
    let own = format!("http://{}", s.addr);
    for origin in [
        "http://evil.example",
        "null",
        "https://127.0.0.1",
        &format!("{own}/x"),
    ] {
        let r = s.get("/api/tickets", &[("Origin", origin)]).await;
        assert_eq!(r.status, 403, "{origin}");
        r.assert_security_headers();
    }
    // Its own origin is fine (the tool's socket is missing: not the check).
    let r = s.get("/api/tickets", &[("Origin", &own)]).await;
    assert_eq!(r.status, 503);
}

#[tokio::test]
async fn nothing_but_get_works_and_a_post_needs_its_origin() {
    let s = start("methods", &[]).await;
    let own = format!("http://{}", s.addr);
    let r = s
        .request(
            "POST",
            "/api/answer",
            Some(&s.addr),
            &[("Content-Length", "0")],
        )
        .await;
    assert_eq!(r.status, 403, "no Origin");
    let r = s
        .request(
            "POST",
            "/api/answer",
            Some(&s.addr),
            &[("Origin", "http://evil.example"), ("Content-Length", "0")],
        )
        .await;
    assert_eq!(r.status, 403, "foreign Origin");
    let r = s
        .request(
            "POST",
            "/api/answer",
            Some(&s.addr),
            &[("Origin", &own), ("Content-Length", "0")],
        )
        .await;
    assert_eq!(r.status, 403, "an Origin of its own, but no token");
    let r = s
        .request("PUT", "/api/answer", Some(&s.addr), &[("Origin", &own)])
        .await;
    assert_eq!(r.status, 405);
    assert_eq!(r.header("allow"), Some("GET, POST"));
    let r = s.get("/api/answer", &[]).await;
    assert_eq!(r.status, 405);
    assert_eq!(r.header("allow"), Some("POST"));
    // A preflight gets no CORS answer.
    let r = s
        .request(
            "OPTIONS",
            "/api/tickets",
            Some(&s.addr),
            &[("Origin", "http://evil.example")],
        )
        .await;
    assert_eq!(r.status, 403);
    assert!(
        r.headers
            .iter()
            .all(|(k, _)| !k.starts_with("access-control-"))
    );
}

#[tokio::test]
async fn every_kind_of_response_has_the_headers() {
    static ASSETS: &[(&str, &[u8])] = &[("/index.html", b"<p>app</p>")];
    let s = start("headers", ASSETS).await;
    for path in [
        "/",
        "/api/tickets",
        "/api/nope",
        "/missing.js",
        "/some/route",
    ] {
        s.get(path, &[]).await.assert_security_headers();
    }
}

// ---- The front end ----

#[tokio::test]
async fn without_a_front_end_the_root_says_so() {
    let s = start("nofront", &[]).await;
    let r = s.get("/", &[]).await;
    assert_eq!(r.status, 200);
    assert!(r.body.contains("front end isn't built"));
    assert_eq!(s.get("/app.js", &[]).await.status, 404);
}

#[tokio::test]
async fn an_embedded_front_end_is_served_with_its_routes() {
    static ASSETS: &[(&str, &[u8])] = &[
        ("/index.html", b"<p>app</p>"),
        ("/assets/app.js", b"console.log(1)"),
    ];
    let s = start("front", ASSETS).await;
    let r = s.get("/", &[]).await;
    assert_eq!((r.status, r.body.as_str()), (200, "<p>app</p>"));
    let r = s.get("/assets/app.js", &[]).await;
    assert_eq!(
        r.header("content-type"),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(
        s.get("/tickets/x", &[]).await.body,
        "<p>app</p>",
        "a route of the app"
    );
    assert_eq!(s.get("/assets/gone.js", &[]).await.status, 404);
    assert_eq!(s.get("/api/nope", &[]).await.status, 404);
}

// ---- Routes against fake sockets ----

#[tokio::test]
async fn types_are_regisseurs_types() {
    let s = start("types", &[]).await;
    fake(&s.sock("regisseur"), |req| {
        match req["op"].as_str().unwrap() {
            "types" => Reply::Lines(vec![
                json!({"ok": true, "types": {"note": {"x-headline": "text"}}}),
            ]),
            op => panic!("{op}"),
        }
    });
    let r = s.get("/api/types", &[]).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["types"]["note"]["x-headline"], "text");
    assert!(r.json().get("ok").is_none());
}

#[tokio::test]
async fn each_instance_answers_with_its_own_configuration() {
    let s = start_two("two-instance", false).await;
    for name in ["a", "b"] {
        fake(&s.instance_sock(name, "regisseur"), move |req| {
            match req["op"].as_str().unwrap() {
                "instance" => Reply::Lines(vec![
                    json!({"ok": true, "name": name, "commit": {"short": format!("c-{name}")}, "roles": {}}),
                ]),
                op => panic!("{op}"),
            }
        });
    }
    for name in ["a", "b"] {
        let r = s.get(&format!("/api/i/{name}/instance"), &[]).await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.json()["name"], name);
        assert_eq!(r.json()["commit"]["short"], format!("c-{name}"));
        assert!(r.json().get("ok").is_none());
    }
    let r = s.get("/api/i/c/instance", &[]).await;
    assert_eq!(r.status, 404);
    assert_eq!(r.json()["error"], "no such instance");
    // Read-only: no POST.
    let t = s.token().await;
    let r = s
        .post("/api/i/a/instance", "{}", Some(&t), Some(&s.own()))
        .await;
    assert_eq!(r.status, 404);
}

#[tokio::test]
async fn tickets_and_a_ticket() {
    let s = start("tickets", &[]).await;
    fake(&s.sock("regisseur"), |req| {
        match req["op"].as_str().unwrap() {
            "ls" => Reply::Lines(vec![
                json!({"ok": true, "tickets": [{"ticket": "t1"}], "asked": req["finished"], "slots": {"max": 2, "used": 0}, "queue": []}),
            ]),
            "show" if req["ticket"] == "t1" => Reply::Lines(vec![
                json!({"ok": true, "ticket": {"ticket": "t1", "state": "working", "text": "What to do.\n"}}),
            ]),
            "show" => Reply::Lines(vec![json!({"ok": false, "error": "no ticket nope"})]),
            op => panic!("{op}"),
        }
    });
    let r = s.get("/api/tickets", &[]).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("application/json"));
    assert_eq!(r.json()["tickets"][0]["ticket"], "t1");
    assert_eq!(r.json()["slots"]["max"], 2);
    assert!(r.json().get("ok").is_none());
    // Finished tickets: 20 by default, a number from 0 to 200 when asked.
    assert_eq!(r.json()["asked"], 20);
    let r = s.get("/api/tickets?finished=0", &[]).await;
    assert_eq!(r.json()["asked"], 0);
    let r = s.get("/api/tickets?finished=200", &[]).await;
    assert_eq!(r.json()["asked"], 200);
    for bad in ["201", "-1", "x", ""] {
        let r = s.get(&format!("/api/tickets?finished={bad}"), &[]).await;
        assert_eq!(r.status, 400, "{bad}");
    }
    let r = s.get("/api/tickets/t1", &[]).await;
    assert_eq!(r.json()["ticket"]["state"], "working");
    assert_eq!(r.json()["ticket"]["text"], "What to do.\n");
    assert_eq!(s.get("/api/tickets/nope", &[]).await.status, 404);
    // Ids that aren't ticket ids never reach the tool.
    assert_eq!(s.get("/api/tickets/..", &[]).await.status, 404);
    assert_eq!(s.get("/api/tickets/a%2Fb", &[]).await.status, 404);
}

#[tokio::test]
async fn a_tickets_messages_are_its_agents_and_its_refs() {
    let s = start("messages", &[]).await;
    fake(&s.sock("regisseur"), |req| {
        assert_eq!(req["ticket"], "t1");
        Reply::Lines(vec![json!({"ok": true, "ticket": {"ticket": "t1",
            "agents": [{"role": "worker", "vm": "c6171bbd"}]}})])
    });
    // Lines as mime writes them (docs/design/mime.md, Messages): an agent is `ROLE:VM`.
    let line = |id: &str, from: &str, to: &str, ty: &str, refs: Value| {
        json!({"id": id, "at": "2026-11-28T10:04:12Z", "from": from, "to": to, "type": ty,
               "refs": refs, "body": {"text": "x"}})
    };
    let record = vec![
        line("01", "system", "worker:c6171bbd", "task", json!([])),
        line("02", "worker:aaaa0000", "human", "question", json!([])),
        line("03", "worker:c6171bbd", "human", "question", json!([])),
        line("04", "human", "worker:c6171bbd", "answer", json!([])),
        line("05", "human", "worker:aaaa0000", "answer", json!(["t2"])),
        line("06", "human", "worker:bbbb1111", "answer", json!(["t1"])),
        // Another role's VM that happens to share the id isn't this ticket's agent.
        line("07", "reviewer:c6171bbd", "human", "finding", json!([])),
    ];
    fake(&s.sock("mime"), move |req| {
        assert_eq!(req["op"], "log");
        Reply::Lines(vec![json!({"ok": true, "lines": record})])
    });
    let r = s.get("/api/tickets/t1/messages", &[]).await;
    assert_eq!(r.status, 200);
    let body = r.json();
    let ids: Vec<&str> = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["01", "03", "04", "06"]);
    assert_eq!(r.json()["complete"], true);
}

#[tokio::test]
async fn a_finished_tickets_agents_are_found_by_its_task() {
    let s = start("finished", &[]).await;
    fake(&s.sock("regisseur"), |_| {
        Reply::Lines(vec![
            json!({"ok": true, "work": "https://github.com/o/work", "ticket": {"ticket": "t1", "state": "done", "agents": []}}),
        ])
    });
    let line = |id: &str, from: &str, to: &str, ty: &str, refs: Value| json!({"id": id, "from": from, "to": to, "type": ty, "refs": refs, "body": {}});
    let record = vec![
        line(
            "01",
            "system",
            "worker:c6171bbd",
            "task",
            json!(["https://github.com/o/work/blob/HEAD/tickets/t1.md"]),
        ),
        line(
            "02",
            "system",
            "worker:other",
            "task",
            json!(["https://github.com/o/work/blob/HEAD/tickets/t2.md"]),
        ),
        line("03", "worker:c6171bbd", "human", "question", json!([])),
        line("04", "human", "worker:c6171bbd", "answer", json!([])),
        line("05", "worker:other", "human", "question", json!([])),
        // Another instance's work repo has a ticket of the same id, with its own agent.
        line(
            "06",
            "system",
            "worker:elsewhere",
            "task",
            json!(["https://github.com/p/work/blob/HEAD/tickets/t1.md"]),
        ),
        line("07", "worker:elsewhere", "human", "question", json!([])),
    ];
    fake(&s.sock("mime"), move |_| {
        Reply::Lines(vec![json!({"ok": true, "lines": record})])
    });
    let r = s.get("/api/tickets/t1/messages", &[]).await;
    let ids: Vec<String> = r.json()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, ["01", "03", "04"]);
}

#[tokio::test]
async fn a_review_the_lead_proposed_is_in_the_conversation_of_its_ticket() {
    let s = start("proposed-review", &[]).await;
    fake(&s.sock("regisseur"), |_| {
        Reply::Lines(vec![
            json!({"ok": true, "work": "https://github.com/o/work", "ticket": {"ticket": "t1", "state": "review", "agents": []}}),
        ])
    });
    let line = |id: &str, ty: &str, refs: Value| json!({"id": id, "from": "lead:v1", "to": "human", "type": ty, "refs": refs, "body": {}});
    let record = vec![
        line(
            "01",
            "propose-review",
            json!([
                "https://github.com/o/r/pull/3",
                "https://github.com/o/work/blob/HEAD/tickets/t1.md"
            ]),
        ),
        line(
            "02",
            "propose-review",
            json!(["https://github.com/o/work/blob/HEAD/tickets/t2.md"]),
        ),
        line(
            "03",
            "reply",
            json!(["https://github.com/o/work/blob/HEAD/tickets/t1.md"]),
        ),
        // The same ticket id in another work repo.
        line(
            "04",
            "propose-review",
            json!(["https://github.com/p/work/blob/HEAD/tickets/t1.md"]),
        ),
    ];
    fake(&s.sock("mime"), move |_| {
        Reply::Lines(vec![json!({"ok": true, "lines": record})])
    });
    let r = s.get("/api/tickets/t1/messages", &[]).await;
    let ids: Vec<String> = r.json()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, ["01"]);
}

#[tokio::test]
async fn a_missing_socket_is_said_and_the_rest_work() {
    let s = start("missing", &[]).await;
    // Only mime is up.
    fake(&s.sock("mime"), |_| {
        Reply::Lines(vec![json!({"ok": true, "lines": []})])
    });
    for path in [
        "/api/tickets",
        "/api/tickets/t1",
        "/api/tickets/t1/messages",
    ] {
        let r = s.get(path, &[]).await;
        assert_eq!(r.status, 503, "{path}");
        assert_eq!(r.json()["tool"], "regisseur");
        assert_eq!(r.json()["available"], false);
        r.assert_security_headers();
    }
    let r = s.get("/api/egress", &[]).await;
    assert_eq!((r.status, r.json()["tool"].as_str()), (503, Some("barre")));
    // The page and the others still work.
    assert_eq!(s.get("/", &[]).await.status, 200);
}

#[tokio::test]
async fn egress_is_barres_recent_for_a_vm() {
    let s = start("egress", &[]).await;
    fake(&s.sock("regisseur"), |_| {
        Reply::Lines(vec![json!({"ok": true, "tickets": [
            {"ticket": "t1", "agents": [{"role": "worker", "vm": "vmA"}]}]})])
    });
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    fake(&s.sock("barre"), move |req| {
        seen2.lock().unwrap().push(req);
        Reply::Lines(vec![
            json!({"ok": true, "lines": [{"id": "b1", "vm": "vmA", "decision": "allow"}]}),
        ])
    });
    let r = s.get("/api/egress?vm=vmA&n=3", &[]).await;
    assert_eq!(r.json()["lines"][0]["decision"], "allow");
    assert_eq!(
        seen.lock().unwrap()[0],
        json!({"op": "recent", "vm": "vmA", "n": 3})
    );
    assert_eq!(s.get("/api/egress?vm=a%20b", &[]).await.status, 400);
    assert_eq!(s.get("/api/egress?n=0", &[]).await.status, 400);
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "bad requests never reached barre"
    );
}

// ---- SSE ----

fn regisseur_events() -> Vec<Value> {
    (1..=3)
        .map(|i| json!({"id": format!("R{i}"), "event": "turn.ended", "n": i}))
        .collect()
}

fn mime_record() -> Vec<Value> {
    (1..=3)
        .map(|i| json!({"id": format!("M{i}"), "from": "vmA", "to": "human", "type": "progress"}))
        .collect()
}

#[tokio::test]
async fn without_a_cursor_the_stream_starts_from_the_last_hour() {
    let s = start("stream", &[]).await;
    let reg = Arc::new(Mutex::new(Vec::new()));
    let mim = Arc::new(Mutex::new(Vec::new()));
    let (r2, m2) = (reg.clone(), mim.clone());
    fake(&s.sock("regisseur"), move |req| {
        r2.lock().unwrap().push(req.clone());
        follow(&req, &[])
    });
    fake(&s.sock("mime"), move |req| {
        m2.lock().unwrap().push(req.clone());
        follow(&req, &mime_record())
    });
    let mut ev = s.stream("/api/stream", &[]).await;
    let mut statuses = 0;
    while statuses < 2 {
        let e = ev.next().await;
        assert_eq!(e.name.as_deref(), Some("status"));
        statuses += 1;
    }
    // Both are asked from a ULID for an hour ago: the time part decodes to it.
    let hour_ago = |req: &Value| {
        const A: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
        let after = req["after"].as_str().expect("an after").to_string();
        assert_eq!(after.len(), 26);
        let ms = after[..10]
            .chars()
            .fold(0u64, |n, c| n * 32 + A.find(c).unwrap() as u64);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let ago = (now - ms) / 1000;
        assert!((3590..=3700).contains(&ago), "{ago}s ago");
    };
    hour_ago(&reg.lock().unwrap()[0]);
    hour_ago(&mim.lock().unwrap()[0]);
}

#[tokio::test]
async fn the_stream_resumes_from_last_event_id() {
    let s = start("resume", &[]).await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    fake(&s.sock("regisseur"), move |req| {
        seen2.lock().unwrap().push(("regisseur", req.clone()));
        follow(&req, &regisseur_events())
    });
    let seen3 = seen.clone();
    fake(&s.sock("mime"), move |req| {
        seen3.lock().unwrap().push(("mime", req.clone()));
        follow(&req, &mime_record())
    });
    let mut ev = s
        .stream("/api/stream", &[("Last-Event-ID", "r=R1;m=M2")])
        .await;
    let mut got = Vec::new();
    while got.len() < 3 {
        let e = ev.next().await;
        if e.name.as_deref() != Some("status") {
            got.push(e);
        }
    }
    // Only what came after: R2, R3 from regisseur and M3 from mime.
    let mut ids: Vec<String> = got
        .iter()
        .map(|e| e.data["id"].as_str().unwrap().to_string())
        .collect();
    ids.sort();
    assert_eq!(ids, ["M3", "R2", "R3"]);
    for e in &got {
        assert_eq!(e.name.as_deref(), e.data["source"].as_str());
        assert_eq!(e.data["event"]["id"], e.data["id"]);
    }
    // Each event's id is the cursor after it, so a reconnect there loses nothing.
    let last_reg = got
        .iter()
        .rfind(|e| e.data["source"] == "regisseur")
        .unwrap();
    assert!(
        last_reg.id.as_deref().unwrap().starts_with("r=R3;"),
        "{:?}",
        last_reg.id
    );
    {
        let requests = seen.lock().unwrap();
        let asked = |tool: &str, after: &str| {
            requests
                .iter()
                .any(|(t, r)| *t == tool && r["after"] == after)
        };
        assert!(asked("regisseur", "R1"));
        assert!(asked("mime", "M2"));
    }
    // An id that isn't one is ignored.
    let mut ev = s
        .stream("/api/stream", &[("Last-Event-ID", "r=;m=x y; $$")])
        .await;
    ev.next().await;
}

#[tokio::test]
async fn the_stream_carries_barres_lines_with_their_cursor() {
    let s = start_with_metrics("stream-barre").await;
    own_vms(&s, "main", &["vmA"]).await;
    let lines: Vec<Value> = (1..=2)
        .map(|i| json!({"id": format!("B{i}"), "vm": "vmA", "decision": "refuse"}))
        .collect();
    fake(&s.sock("barre"), move |req| follow(&req, &lines));
    let mut ev = s.stream("/api/stream", &[("Last-Event-ID", "b=B0")]).await;
    let mut got = Vec::new();
    while got.len() < 2 {
        let e = ev.next().await;
        if e.name.as_deref() == Some("barre") {
            got.push(e);
        }
    }
    assert_eq!(got[0].data["id"], "B1");
    assert_eq!(got[0].data["source"], "barre");
    assert!(
        got[1].id.as_deref().unwrap().ends_with(";b=B2"),
        "{:?}",
        got[1].id
    );
}

#[tokio::test]
async fn a_fresh_stream_starts_barre_from_the_last_hour() {
    let s = start_with_metrics("stream-barre-hour").await;
    own_vms(&s, "main", &["vmA"]).await;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let asked2 = asked.clone();
    fake(&s.sock("barre"), move |req| {
        asked2.lock().unwrap().push(req.clone());
        follow(
            &req,
            &[json!({"id": "B1", "vm": "vmA", "decision": "refuse"})],
        )
    });
    let mut ev = s.stream("/api/stream", &[]).await;
    loop {
        if ev.next().await.name.as_deref() == Some("barre") {
            break;
        }
    }
    let after = asked.lock().unwrap()[0]["after"]
        .as_str()
        .unwrap()
        .to_string();
    let hour_ago = webapp::sse::ulid_ago(Duration::from_secs(3600));
    // The cursor is a ULID made from a time about an hour ago.
    let ms = |id: &str| webapp::sse::ulid_ms(id).unwrap() as i64;
    assert!(
        (ms(&after) - ms(&hour_ago)).abs() < 5000,
        "{after} vs {hour_ago}"
    );
}

#[tokio::test]
async fn the_stream_asks_again_from_its_cursor_when_a_socket_goes_and_comes_back() {
    let s = start("reconnect", &[]).await;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let asked2 = asked.clone();
    // The first connection gets one line and is closed; later ones, the rest.
    fake(&s.sock("mime"), move |req| {
        let mut asked = asked2.lock().unwrap();
        asked.push(req.clone());
        let lines = mime_record();
        if asked.len() == 1 {
            Reply::Lines(vec![json!({"ok": true}), lines[0].clone()])
        } else {
            follow(&req, &lines)
        }
    });
    // regisseur isn't there at all.
    let mut ev = s.stream("/api/stream", &[("Last-Event-ID", "m=M0")]).await;
    let mut seen = Vec::new();
    while seen
        .iter()
        .filter(|e: &&Event| e.name.as_deref() == Some("mime"))
        .count()
        < 3
    {
        seen.push(ev.next().await);
    }
    let ids: Vec<&str> = seen
        .iter()
        .filter(|e| e.name.as_deref() == Some("mime"))
        .map(|e| e.data["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["M1", "M2", "M3"], "no line twice, none missed");
    assert_eq!(asked.lock().unwrap()[1]["after"], "M1");
    let down = seen
        .iter()
        .find(|e| e.name.as_deref() == Some("status") && e.data["source"] == "regisseur")
        .expect("regisseur said to be down");
    assert_eq!(down.data["available"], false);
}

/// The next status event of `source`, skipping the rest.
async fn next_status(ev: &mut Events, source: &str) -> Event {
    loop {
        let e = ev.next().await;
        if e.name.as_deref() == Some("status") && e.data["source"] == source {
            return e;
        }
    }
}

#[tokio::test]
async fn a_tool_that_stops_answering_is_down_once_and_up_again_once() {
    let s = start_instances_replying(
        "stalled",
        &["main"],
        &[],
        webapp::session::TTL,
        false,
        Some(Duration::from_millis(300)),
    )
    .await;
    let stalled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stalled2 = stalled.clone();
    // The socket accepts and follows, but `ls` waits for ever while stalled.
    fake(&s.sock("regisseur"), move |req| {
        if req["op"] == "follow" {
            follow(&req, &[])
        } else if stalled2.load(std::sync::atomic::Ordering::SeqCst) {
            Reply::Stream(vec![])
        } else {
            Reply::Lines(vec![json!({"ok": true, "tickets": []})])
        }
    });
    fake(&s.sock("mime"), |req| follow(&req, &[]));
    let mut ev = s.stream("/api/stream", &[]).await;
    assert_eq!(
        next_status(&mut ev, "regisseur").await.data["available"],
        true
    );
    assert_eq!(next_status(&mut ev, "mime").await.data["available"], true);

    // A healthy call says nothing.
    assert_eq!(s.get("/api/tickets", &[]).await.status, 200);

    stalled.store(true, std::sync::atomic::Ordering::SeqCst);
    for _ in 0..2 {
        assert_ne!(s.get("/api/tickets", &[]).await.status, 200);
    }
    let down = next_status(&mut ev, "regisseur").await;
    assert_eq!(down.data["available"], false);
    assert!(
        down.data["error"]
            .as_str()
            .unwrap()
            .contains("didn't answer"),
        "{down:?}"
    );

    stalled.store(false, std::sync::atomic::Ordering::SeqCst);
    for _ in 0..2 {
        assert_eq!(s.get("/api/tickets", &[]).await.status, 200);
    }
    assert_eq!(
        next_status(&mut ev, "regisseur").await.data["available"],
        true
    );

    // Nothing more: not another down or up, and nothing for mime.
    let more = tokio::time::timeout(Duration::from_millis(500), ev.next()).await;
    assert!(more.is_err(), "an extra event: {more:?}");
}

#[tokio::test]
async fn the_egress_stream_follows_a_vm_and_resumes() {
    let s = start_with_metrics("egress-stream").await;
    own_vms(&s, "main", &["vmA"]).await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    let lines: Vec<Value> = (1..=3)
        .map(|i| json!({"id": format!("B{i}"), "vm": "vmA", "decision": "refuse"}))
        .collect();
    fake(&s.sock("barre"), move |req| {
        seen2.lock().unwrap().push(req.clone());
        follow(&req, &lines)
    });
    let mut ev = s
        .stream("/api/egress/stream?vm=vmA", &[("Last-Event-ID", "B1")])
        .await;
    let status = ev.next().await;
    assert_eq!(status.name.as_deref(), Some("status"));
    let e = ev.next().await;
    assert_eq!(
        (e.id.as_deref(), e.name.as_deref()),
        (Some("B2"), Some("barre"))
    );
    assert_eq!(e.data["event"]["decision"], "refuse");
    assert_eq!(ev.next().await.id.as_deref(), Some("B3"));
    assert_eq!(
        seen.lock().unwrap()[0],
        json!({"op": "follow", "vm": "vmA", "after": "B1"})
    );
    // Without barre, the stream says so.
    let none = start("egress-none", &[]).await;
    let mut ev = none.stream("/api/egress/stream", &[]).await;
    let e = ev.next().await;
    assert_eq!(
        (e.name.as_deref(), &e.data["available"]),
        (Some("status"), &json!(false))
    );
    assert_eq!(e.data["source"], "barre");
}

// ---- Writes ----

impl Server {
    fn own(&self) -> String {
        format!("http://{}", self.addr)
    }

    async fn token(&self) -> String {
        let r = self.get("/api/session", &[]).await;
        assert_eq!(r.status, 200);
        assert_eq!(r.header("cache-control"), Some("no-store"));
        r.json()["token"].as_str().unwrap().to_string()
    }

    /// A POST of `body`, with an Origin of its own and the token, unless said otherwise.
    async fn post(
        &self,
        path: &str,
        body: &str,
        token: Option<&str>,
        origin: Option<&str>,
    ) -> Response {
        let len = body.len().to_string();
        let mut h = vec![
            ("Content-Type", "application/json"),
            ("Content-Length", &len),
        ];
        if let Some(t) = token {
            h.push(("X-CSRF-Token", t));
        }
        if let Some(o) = origin {
            h.push(("Origin", o));
        }
        let mut s = TcpStream::connect(&self.addr).await.unwrap();
        let mut req = format!(
            "POST {path} HTTP/1.1\r\nConnection: close\r\nHost: {}\r\n",
            self.addr
        );
        for (k, v) in h {
            req += &format!("{k}: {v}\r\n");
        }
        req += &format!("\r\n{body}");
        s.write_all(req.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        Response::parse(&String::from_utf8(raw).unwrap())
    }
}

type Sent = Arc<Mutex<Vec<Value>>>;

/// A ticket `t1` with an agent `worker:vmA`, and a record with its question `Q1`.
fn answerable(s: &Server, record: Vec<Value>) -> Sent {
    fake(&s.sock("regisseur"), |req| {
        Reply::Lines(vec![match req["op"].as_str() {
            Some("stop") if req["ticket"] == "t1" => json!({"ok": true}),
            Some("stop") => json!({"ok": false, "error": "no ticket nope"}),
            _ => json!({"ok": true, "ticket": {"ticket": req["ticket"],
                "agents": [{"role": "worker", "vm": "vmA"}]}}),
        }])
    });
    let sent: Sent = Arc::default();
    let seen = sent.clone();
    fake(&s.sock("mime"), move |req| {
        if req["op"] == "send" {
            seen.lock().unwrap().push(req);
            return Reply::Lines(vec![json!({"ok": true, "id": "A1"})]);
        }
        Reply::Lines(vec![json!({"ok": true, "lines": record})])
    });
    sent
}

fn q(id: &str, from: &str, to: &str, ty: &str) -> Value {
    json!({"id": id, "from": from, "to": to, "type": ty, "outcome": "accepted", "body": {"text": "x"}})
}

const ANSWER: &str = r#"{"ticket":"t1","question":"Q1","text":"Merge them"}"#;

#[tokio::test]
async fn a_token_is_needed_and_a_wrong_one_is_refused() {
    let s = start("tokens", &[]).await;
    let sent = answerable(&s, vec![q("Q1", "worker:vmA", "human", "question")]);
    let own = s.own();
    let r = s.post("/api/answer", ANSWER, None, Some(&own)).await;
    assert_eq!(r.status, 403);
    assert!(r.json()["error"].as_str().unwrap().contains("X-CSRF-Token"));
    r.assert_security_headers();
    let r = s
        .post("/api/answer", ANSWER, Some("0123"), Some(&own))
        .await;
    assert_eq!(r.status, 403);
    let r = s
        .post("/api/stop", r#"{"ticket":"t1"}"#, Some("0123"), Some(&own))
        .await;
    assert_eq!(r.status, 403);
    assert!(sent.lock().unwrap().is_empty(), "nothing was sent");
}

#[tokio::test]
async fn a_token_expires() {
    let s = start_with("expiry", &[], Duration::from_millis(150)).await;
    let sent = answerable(&s, vec![q("Q1", "worker:vmA", "human", "question")]);
    let t = s.token().await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    let r = s
        .post("/api/answer", ANSWER, Some(&t), Some(&s.own()))
        .await;
    assert_eq!(r.status, 403);
    assert!(r.json()["error"].as_str().unwrap().contains("expired"));
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_token_from_before_a_restart_is_refused() {
    let old = start("restart-a", &[]).await;
    let t = old.token().await;
    let new = start("restart-b", &[]).await;
    answerable(&new, vec![q("Q1", "worker:vmA", "human", "question")]);
    let r = new
        .post("/api/answer", ANSWER, Some(&t), Some(&new.own()))
        .await;
    assert_eq!(r.status, 403);
    assert!(r.json()["error"].as_str().unwrap().contains("restarted"));
}

#[tokio::test]
async fn a_write_needs_the_apps_own_origin_even_with_a_token() {
    let s = start("write-origin", &[]).await;
    let sent = answerable(&s, vec![q("Q1", "worker:vmA", "human", "question")]);
    let t = s.token().await;
    for origin in [
        None,
        Some("http://evil.example"),
        Some("null"),
        Some("https://x"),
    ] {
        for path in ["/api/answer", "/api/stop"] {
            let r = s.post(path, ANSWER, Some(&t), origin).await;
            assert_eq!(r.status, 403, "{path} {origin:?}");
        }
    }
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_answer_goes_to_the_agent_with_the_question_in_refs() {
    let s = start("answer", &[]).await;
    let sent = answerable(&s, vec![q("Q1", "worker:vmA", "human", "question")]);
    let t = s.token().await;
    let r = s
        .post("/api/answer", ANSWER, Some(&t), Some(&s.own()))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.json()["id"], "A1");
    let sent = sent.lock().unwrap();
    assert_eq!(
        sent[0],
        json!({"op": "send", "type": "answer", "to": "worker:vmA", "refs": ["Q1"], "body": {"text": "Merge them"}})
    );
}

/// `question`, `answer` and `progress` are the platform's types, with fixed
/// schemas (regisseur's `types/`): what the app sends fits the answer's, and
/// the question it answers is shaped as the question's requires.
#[tokio::test]
async fn an_answer_fits_the_built_in_types() {
    // Compiled in: the test may run on another machine than the one that built it.
    let schema = |n: &str| -> Value {
        serde_json::from_str(match n {
            "answer" => include_str!("../../regisseur/types/answer.json"),
            "question" => include_str!("../../regisseur/types/question.json"),
            _ => include_str!("../../regisseur/types/progress.json"),
        })
        .unwrap()
    };
    let (answer, question) = (schema("answer"), schema("question"));
    let s = start("answer-builtin", &[]).await;
    let sent = answerable(&s, vec![q("Q1", "worker:vmA", "human", "question")]);
    let t = s.token().await;
    let r = s
        .post("/api/answer", ANSWER, Some(&t), Some(&s.own()))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let sent = sent.lock().unwrap();
    let body = sent[0]["body"].as_object().unwrap();
    for f in answer["required"].as_array().unwrap() {
        assert!(body.contains_key(f.as_str().unwrap()), "{f}");
    }
    for k in body.keys() {
        assert!(answer["properties"].get(k).is_some(), "{k} isn't in answer");
    }
    assert_eq!(answer["additionalProperties"], false);
    assert_eq!(question["required"], json!(["text"]));
    assert_eq!(schema("progress")["required"], json!(["text"]));
}

#[tokio::test]
async fn only_an_open_question_of_the_ticket_is_answered() {
    let s = start("notopen", &[]).await;
    let mut refused = q("Q5", "worker:vmA", "human", "question");
    refused["outcome"] = json!("refused");
    let record = vec![
        q("Q1", "worker:vmA", "human", "question"),
        q("Q1a", "human", "worker:vmA", "answer"), // answers Q1
        q("Q2", "worker:vmA", "human", "question"),
        q("P3", "worker:vmA", "human", "progress"), // not a question
        q("Q4", "worker:vmA", "system", "question"), // not to the human
        refused,
        q("Q6", "worker:other", "human", "question"), // not this ticket's agent (and not in it)
        // Another ticket's, by ref only.
        json!({"id": "Q7", "from": "worker:gone", "to": "human", "type": "question", "refs": ["t1"]}),
    ];
    let sent = answerable(&s, record);
    let t = s.token().await;
    let own = s.own();
    let body = |q: &str| format!(r#"{{"ticket":"t1","question":"{q}","text":"yes"}}"#);
    for (id, why) in [
        ("Q1", "answered"),
        ("P3", "not a question"),
        ("Q4", "not to the human"),
        ("Q5", "refused by mime"),
        ("Q6", "another ticket's"),
        ("Q7", "from a VM the ticket no longer has"),
        ("NOPE", "not in the record"),
    ] {
        let r = s.post("/api/answer", &body(id), Some(&t), Some(&own)).await;
        assert_eq!(r.status, 409, "{why}: {}", r.body);
    }
    assert!(sent.lock().unwrap().is_empty());
    // Q2 is open.
    let r = s
        .post("/api/answer", &body("Q2"), Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
}

#[tokio::test]
async fn bodies_are_small_json_without_unknown_fields() {
    let s = start("bodies", &[]).await;
    let sent = answerable(&s, vec![q("Q1", "worker:vmA", "human", "question")]);
    let t = s.token().await;
    let own = s.own();
    for (body, status) in [
        (
            r#"{"ticket":"t1","question":"Q1","text":"x","as":"system"}"#,
            400,
        ),
        (r#"{"ticket":"t1","question":"Q1"}"#, 400),
        (r#"{"ticket":"../x","question":"Q1","text":"x"}"#, 400),
        (r#"{"ticket":"t1","question":"Q1","text":"  "}"#, 400),
        ("not json", 400),
    ] {
        let r = s.post("/api/answer", body, Some(&t), Some(&own)).await;
        assert_eq!(r.status, status, "{body}");
    }
    let r = s
        .post(
            "/api/stop",
            r#"{"ticket":"t1","force":true}"#,
            Some(&t),
            Some(&own),
        )
        .await;
    assert_eq!(r.status, 400);
    let big = format!(
        r#"{{"ticket":"t1","question":"Q1","text":"{}"}}"#,
        "x".repeat(161 << 10)
    );
    let r = s.post("/api/answer", &big, Some(&t), Some(&own)).await;
    assert_eq!(r.status, 413);
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn mimes_refusal_is_passed_back() {
    let s = start("mimerefuses", &[]).await;
    fake(&s.sock("regisseur"), |req| {
        Reply::Lines(vec![json!({"ok": true, "ticket": {"ticket": req["ticket"],
            "agents": [{"role": "worker", "vm": "vmA"}]}})])
    });
    fake(&s.sock("mime"), |req| {
        if req["op"] == "send" {
            return Reply::Lines(vec![
                json!({"ok": false, "error": "the body breaks the schema of answer"}),
            ]);
        }
        Reply::Lines(vec![
            json!({"ok": true, "lines": [q("Q1", "worker:vmA", "human", "question")]}),
        ])
    });
    let t = s.token().await;
    let r = s
        .post("/api/answer", ANSWER, Some(&t), Some(&s.own()))
        .await;
    assert_eq!(r.status, 422);
    assert_eq!(r.json()["error"], "the body breaks the schema of answer");
}

const TASK_URL: &str = "https://github.com/o/work/blob/HEAD/tickets/t1.md";

/// A ticket `t1` with these agents (VMs of `worker`), and a record with its task.
fn noteable(s: &Server, vms: &[&str]) -> Sent {
    let agents: Vec<Value> = vms
        .iter()
        .map(|v| json!({"role": "worker", "vm": v}))
        .collect();
    fake(&s.sock("regisseur"), move |req| {
        Reply::Lines(vec![
            json!({"ok": true, "work": "https://github.com/o/work", "ticket": {"ticket": req["ticket"], "agents": agents}}),
        ])
    });
    let sent: Sent = Arc::default();
    let seen = sent.clone();
    fake(&s.sock("mime"), move |req| {
        if req["op"] == "send" {
            seen.lock().unwrap().push(req);
            return Reply::Lines(vec![json!({"ok": true, "id": "N1"})]);
        }
        let mut task = q("T0", "system", "worker:vmA", "task");
        task["refs"] = json!([TASK_URL]);
        Reply::Lines(vec![json!({"ok": true, "lines": [task]})])
    });
    sent
}

const NOTE: &str = r#"{"ticket":"t1","text":"How is it going?"}"#;

#[tokio::test]
async fn a_note_goes_to_the_agent_as_the_human_with_the_ticket_in_refs() {
    let s = start("note", &[]).await;
    let sent = noteable(&s, &["vmA"]);
    let t = s.token().await;
    let r = s.post("/api/note", NOTE, Some(&t), Some(&s.own())).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.json()["id"], "N1");
    assert_eq!(
        sent.lock().unwrap()[0],
        json!({"op": "send", "type": "note", "to": "worker:vmA", "refs": [TASK_URL], "body": {"text": "How is it going?"}})
    );
}

#[tokio::test]
async fn a_note_needs_the_token_and_the_apps_origin() {
    let s = start("note-guard", &[]).await;
    let sent = noteable(&s, &["vmA"]);
    let t = s.token().await;
    let own = s.own();
    assert_eq!(
        s.post("/api/note", NOTE, None, Some(&own)).await.status,
        403
    );
    assert_eq!(
        s.post("/api/note", NOTE, Some("0123"), Some(&own))
            .await
            .status,
        403
    );
    for origin in [None, Some("http://evil.example"), Some("null")] {
        let r = s.post("/api/note", NOTE, Some(&t), origin).await;
        assert_eq!(r.status, 403, "{origin:?}");
    }
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_note_with_bad_text_or_no_agent_or_no_to_is_refused() {
    let s = start("note-refused", &[]).await;
    let sent = noteable(&s, &["vmA"]);
    let t = s.token().await;
    let own = s.own();
    let big = format!(r#"{{"ticket":"t1","text":"{}"}}"#, "x".repeat(16_385));
    for (body, status) in [
        (r#"{"ticket":"t1","text":"  "}"#.to_string(), 400),
        (r#"{"ticket":"t1"}"#.to_string(), 400),
        (r#"{"ticket":"../x","text":"hi"}"#.to_string(), 400),
        (
            r#"{"ticket":"t1","text":"hi","as":"system"}"#.to_string(),
            400,
        ),
        (
            r#"{"ticket":"t1","text":"hi","to":"worker:other"}"#.to_string(),
            409,
        ),
        (big, 400),
    ] {
        let r = s.post("/api/note", &body, Some(&t), Some(&own)).await;
        assert_eq!(r.status, status, "{body:.60}: {}", r.body);
        assert!(r.json()["error"].is_string());
    }
    // The limit itself is fine.
    let max = format!(r#"{{"ticket":"t1","text":"{}"}}"#, "x".repeat(16_384));
    let r = s.post("/api/note", &max, Some(&t), Some(&own)).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(sent.lock().unwrap().len(), 1);

    // No agent now.
    let s = start("note-noagent", &[]).await;
    let sent = noteable(&s, &[]);
    let t = s.token().await;
    let r = s.post("/api/note", NOTE, Some(&t), Some(&s.own())).await;
    assert_eq!(r.status, 409);
    assert!(r.json()["error"].as_str().unwrap().contains("no agent"));
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn with_two_agents_a_note_names_one() {
    let s = start("note-two", &[]).await;
    let sent = noteable(&s, &["vmA", "vmB"]);
    let t = s.token().await;
    let own = s.own();
    let r = s.post("/api/note", NOTE, Some(&t), Some(&own)).await;
    assert_eq!(r.status, 400);
    assert!(r.json()["error"].as_str().unwrap().contains("`to`"));
    assert!(sent.lock().unwrap().is_empty());
    let body = r#"{"ticket":"t1","text":"hi","to":"worker:vmB"}"#;
    let r = s.post("/api/note", body, Some(&t), Some(&own)).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(sent.lock().unwrap()[0]["to"], "worker:vmB");
}

#[tokio::test]
async fn mimes_refusal_of_a_note_is_passed_back() {
    let s = start("note-mime", &[]).await;
    fake(&s.sock("regisseur"), |req| {
        Reply::Lines(vec![json!({"ok": true, "ticket": {"ticket": req["ticket"],
            "agents": [{"role": "worker", "vm": "vmA"}]}})])
    });
    let why = "a note costs a turn, and this ticket's budget of 5 turns is spent";
    fake(&s.sock("mime"), move |req| {
        if req["op"] == "send" {
            return Reply::Lines(vec![json!({"ok": false, "error": why})]);
        }
        Reply::Lines(vec![json!({"ok": true, "lines": []})])
    });
    let t = s.token().await;
    let r = s.post("/api/note", NOTE, Some(&t), Some(&s.own())).await;
    assert_eq!(r.status, 422);
    assert_eq!(r.json()["error"], why);
    assert_eq!(r.json()["tool"], "mime");
}

#[tokio::test]
async fn a_stop_goes_to_regisseur() {
    let s = start("stop", &[]).await;
    let sent = answerable(&s, vec![]);
    let t = s.token().await;
    let own = s.own();
    let r = s
        .post("/api/stop", r#"{"ticket":"t1"}"#, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.json()["state"], "cancelled");
    let r = s
        .post("/api/stop", r#"{"ticket":"nope"}"#, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 404);
    assert!(sent.lock().unwrap().is_empty(), "no answer was sent");
}

#[tokio::test]
async fn a_stop_regisseur_refuses_is_passed_back() {
    let s = start("stoprefused", &[]).await;
    fake(&s.sock("regisseur"), |_| {
        Reply::Lines(vec![
            json!({"ok": false, "error": "t1 is done: nothing to stop"}),
        ])
    });
    let t = s.token().await;
    let r = s
        .post("/api/stop", r#"{"ticket":"t1"}"#, Some(&t), Some(&s.own()))
        .await;
    assert_eq!(r.status, 409);
    assert_eq!(r.json()["error"], "t1 is done: nothing to stop");
}

#[tokio::test]
async fn an_answer_to_the_second_question_leaves_the_first_open() {
    let s = start("second-answered", &[]).await;
    let mut a = q("A2", "human", "worker:vmA", "answer");
    a["refs"] = json!(["Q2"]);
    let sent = answerable(
        &s,
        vec![
            q("Q1", "worker:vmA", "human", "question"),
            q("Q2", "worker:vmA", "human", "question"),
            a,
        ],
    );
    let t = s.token().await;
    let own = s.own();
    let body = |q: &str| format!(r#"{{"ticket":"t1","question":"{q}","text":"yes"}}"#);
    let r = s
        .post("/api/answer", &body("Q2"), Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 409);
    let r = s
        .post("/api/answer", &body("Q1"), Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(sent.lock().unwrap().len(), 1);
}

// ---- Metrics ----

/// Makes regisseur of `instance` say, in its record and in `ls`, that it has had
/// these VMs, and waits until the metrics have read it: the VMs barre's lines
/// are shown for.
async fn own_vms(s: &Server, instance: &str, vms: &[&str]) {
    let events: Vec<Value> = vms
        .iter()
        .enumerate()
        .map(|(i, vm)| {
            event_ago(
                &format!("7{:025}", i),
                Duration::ZERO,
                json!({"event": "agent.spawned", "vm": vm, "ticket": "t"}),
            )
        })
        .collect();
    let agents: Vec<Value> = vms
        .iter()
        .map(|vm| json!({"role": "worker", "vm": vm}))
        .collect();
    fake(&s.instance_sock(instance, "regisseur"), move |req| {
        if req["op"] == "ls" {
            return Reply::Lines(vec![
                json!({"ok": true, "tickets": [{"ticket": "t", "agents": agents}]}),
            ]);
        }
        paged(&req, &events, "events")
    });
    for _ in 0..200 {
        let r = s.get(&format!("/api/i/{instance}/metrics"), &[]).await;
        if r.json()["sources"]["regisseur"]["loaded"] == true {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the metrics never read regisseur's record");
}

/// An event of regisseur's record `ago` before now.
fn event_ago(id: &str, ago: Duration, mut e: Value) -> Value {
    let at = webapp::metrics::now_ms() - ago.as_millis() as i64;
    e["id"] = json!(id);
    e["at"] = json!(webapp::metrics::iso(at));
    e
}

/// A fake `events`/`follow` over `lines`, paged by `limit` as the tools do.
fn paged(req: &Value, lines: &[Value], key: &str) -> Reply {
    let after = req["after"].as_str().unwrap_or("");
    let rest = lines.iter().filter(|l| l["id"].as_str().unwrap() > after);
    match req["op"].as_str() {
        Some("follow") => {
            let mut out = vec![json!({"ok": true})];
            out.extend(rest.cloned());
            Reply::Stream(out)
        }
        _ => {
            let limit = req["limit"].as_u64().unwrap() as usize;
            let page: Vec<Value> = rest.take(limit).cloned().collect();
            Reply::Lines(vec![json!({"ok": true, key: page})])
        }
    }
}

async fn metrics_when(s: &Server, ready: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..100 {
        let r = s.get("/api/metrics", &[]).await;
        assert_eq!(r.status, 200);
        if ready(&r.json()) {
            return r.json();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the metrics never had what the test waits for");
}

#[tokio::test]
async fn metrics_are_built_from_both_records_in_pages_and_kept_current() {
    let s = start_with_metrics("metrics").await;
    let hour = Duration::from_secs(3600);
    // More than a page, so the paging is used.
    let mut events: Vec<Value> = (0..1500)
        .map(|i| {
            event_ago(
                &format!("7{:025}", 100 + i),
                hour,
                json!({"event": "not-ready", "ticket": "t", "vm": "v", "reason": "r", "kind": "check"}),
            )
        })
        .collect();
    events.push(event_ago("8", Duration::ZERO, json!({"event": "ticket.state", "ticket": "t", "from": "in-flight", "to": "done", "why": "merged", "by": "regisseur"})));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let asked2 = asked.clone();
    fake(&s.sock("regisseur"), move |req| {
        asked2.lock().unwrap().push(req.clone());
        paged(&req, &events, "events")
    });
    let record = vec![{
        let mut l = event_ago(
            "1",
            hour,
            json!({"from": "x", "to": "system", "type": "t", "outcome": "refused", "reason": "unknown type"}),
        );
        l["id"] = json!("7000000000000000000000001");
        l
    }];
    fake(&s.sock("mime"), move |req| paged(&req, &record, "lines"));
    // Refusals from 5 days ago: more than the old in-memory ring held.
    let barre_lines = vec![
        event_ago(
            "7000000000000000000000001",
            Duration::from_secs(5 * 86_400),
            json!({"decision": "refuse", "vm": "v", "name": "old.example"}),
        ),
        event_ago(
            "7000000000000000000000002",
            hour,
            json!({"decision": "refuse", "vm": "v", "name": "new.example"}),
        ),
    ];
    let barre_asked = Arc::new(Mutex::new(Vec::new()));
    let barre_asked2 = barre_asked.clone();
    fake(&s.sock("barre"), move |req| {
        barre_asked2.lock().unwrap().push(req.clone());
        paged(&req, &barre_lines, "lines")
    });
    let m = metrics_when(&s, |m| {
        m["throughput"]["total"] == 1
            && m["refusals"]["mime"]["total"] == 1
            && m["refusals"]["barre"]["total"] == 2
    })
    .await;
    assert!(
        barre_asked
            .lock()
            .unwrap()
            .iter()
            .all(|r| r["refused"] == true)
    );
    let checks: u64 = m["failed_ready"]["per_day"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["check"].as_u64().unwrap())
        .sum();
    assert_eq!(checks, 1500, "every page was folded");
    assert_eq!(m["range"], "7d", "the default range");
    // barre's section is a record's: no "since", no note.
    assert!(m["refusals"]["barre"]["since"].is_null());
    assert!(m["refusals"]["barre"]["note"].is_null());
    // The reader's `follow` comes right after its last page: wait for it, or it
    // may land among the requests counted below.
    for _ in 0..200 {
        if asked.lock().unwrap().iter().any(|r| r["op"] == "follow") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let before = asked.lock().unwrap().len();
    for _ in 0..5 {
        assert_eq!(s.get("/api/metrics?range=30d", &[]).await.status, 200);
    }
    assert_eq!(
        asked.lock().unwrap().len(),
        before,
        "a request reads no record"
    );
    assert_eq!(
        s.get("/api/metrics?range=30d", &[]).await.json()["range"],
        "30d"
    );
    assert_eq!(
        s.get("/api/metrics?range=1d", &[]).await.json()["days"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let r = s.get("/api/metrics?range=1y", &[]).await;
    assert_eq!(r.status, 400);
    r.assert_security_headers();
}

#[tokio::test]
async fn metrics_with_a_tool_down_say_so_and_the_rest_work() {
    let s = start_with_metrics("metrics-down").await;
    // Only regisseur is up; mime and barre have no socket.
    let events = vec![event_ago(
        "8",
        Duration::ZERO,
        json!({"event": "ticket.state", "ticket": "t", "from": "in-flight", "to": "done", "why": "merged", "by": "regisseur"}),
    )];
    fake(&s.sock("regisseur"), move |req| {
        paged(&req, &events, "events")
    });
    let m = metrics_when(&s, |m| m["throughput"]["total"] == 1).await;
    assert_eq!(m["refusals"]["mime"]["available"], false);
    assert_eq!(m["refusals"]["mime"]["unavailable"], json!(["mime"]));
    assert_eq!(m["cycle"]["available"], false);
    assert_eq!(m["refusals"]["barre"]["available"], false);
    assert_eq!(m["throughput"]["available"], true);
    assert_eq!(m["sources"]["mime"]["loaded"], false);
    assert!(
        m["sources"]["mime"]["error"]
            .as_str()
            .unwrap()
            .contains("mime")
    );
}

// ---- GET /api/history ----

/// A line of a record at `at` (RFC 3339), with the ULID for that time and `n` for the rest.
fn on(at: &str, n: u32, mut l: Value) -> Value {
    let ms = webapp::metrics::parse_time(at).unwrap() as u64;
    let mut id = webapp::sse::ulid_for(ms);
    id.replace_range(16.., &format!("{n:010}"));
    l["id"] = json!(id);
    l["at"] = json!(at);
    l
}

#[tokio::test]
async fn history_is_one_utc_day_of_both_records_merged_in_pages() {
    let s = start("history", &[]).await;
    let ev = |at: &str, n: u32| {
        on(
            at,
            n,
            json!({"event": "turn.started", "ticket": "t", "turn": 1}),
        )
    };
    let mut events = vec![ev("2026-11-26T23:59:59Z", 1)];
    // The day's millisecond before its first, with a random part: sorts after `after`.
    let before_ms = {
        let start = webapp::metrics::parse_time("2026-11-27T00:00:00Z").unwrap() as u64;
        let mut id = webapp::sse::ulid_for(start - 1);
        id.replace_range(16.., "0000000007");
        json!({"id": id, "at": "2026-11-26T23:59:59Z", "event": "turn.started", "ticket": "t"})
    };
    events.push(before_ms);
    // 2300 events inside the day: three pages of 1000.
    for i in 0..2300u32 {
        events.push(ev(
            &format!("2026-11-27T{:02}:{:02}:00Z", i / 120 % 24, i % 60),
            i + 10,
        ));
    }
    events.push(ev("2026-11-28T00:00:00Z", 1));
    events.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let record = vec![
        on(
            "2026-11-26T23:00:00Z",
            1,
            json!({"from": "a", "to": "b", "type": "progress", "outcome": "accepted"}),
        ),
        on(
            "2026-11-27T00:00:00Z",
            900_000,
            json!({"from": "a", "to": "b", "type": "progress", "outcome": "accepted"}),
        ),
        on(
            "2026-11-27T05:30:00Z",
            2,
            json!({"from": "a", "to": "b", "type": "progress", "outcome": "refused", "reason": "no"}),
        ),
        on(
            "2026-11-28T00:00:00Z",
            1,
            json!({"from": "a", "to": "b", "type": "progress", "outcome": "accepted"}),
        ),
    ];
    let (asked_r, asked_m, asked_b) = (
        Arc::new(Mutex::new(0)),
        Arc::new(Mutex::new(0)),
        Arc::new(Mutex::new(0)),
    );
    let (a1, a2, a3) = (asked_r.clone(), asked_m.clone(), asked_b.clone());
    fake(&s.sock("regisseur"), move |req| {
        if req["op"] == "ls" {
            return Reply::Lines(vec![json!({"ok": true, "tickets": [
                {"ticket": "t", "agents": [{"role": "worker", "vm": "vmA"}]}]})]);
        }
        *a1.lock().unwrap() += 1;
        paged(&req, &events, "events")
    });
    fake(&s.sock("mime"), move |req| {
        *a2.lock().unwrap() += 1;
        paged(&req, &record, "lines")
    });
    // barre's record, which gives only the refusals when asked for them.
    let barre_record = [
        json!({"id": "b1", "at": "2026-11-26T10:00:00Z", "decision": "refuse"}),
        json!({"id": "b2", "at": "2026-11-27T10:00:00Z", "decision": "allow"}),
        json!({"id": "b3", "at": "2026-11-27T11:00:00Z", "vm": "vmA", "decision": "refuse"}),
        // A VM of no instance of this host: in none of them.
        json!({"id": "b4", "at": "2026-11-27T11:30:00Z", "vm": "byhand", "decision": "refuse"}),
        json!({"id": "d1", "at": "2026-11-27T12:00:00Z", "vm": "vmA", "event": "dns", "name": "www.apple.com", "type": 1, "answer": "NXDOMAIN", "decision": "refuse", "reason": "name not allowed"}),
        json!({"id": "d3", "at": "2026-11-27T12:00:02Z", "event": "dns", "name": "github.com", "type": 1, "answer": "198.18.0.1", "decision": "allow"}),
        json!({"id": "d5", "at": "2026-11-28T12:00:03Z", "event": "dns", "name": "tomorrow.example", "decision": "refuse"}),
    ];
    fake(&s.sock("barre"), move |req| {
        *a3.lock().unwrap() += 1;
        assert_eq!(req["op"], "log");
        assert_eq!(req["refused"], true, "only the refusals are asked for");
        let only: Vec<Value> = barre_record
            .iter()
            .filter(|l| l["decision"] == "refuse")
            .cloned()
            .collect();
        paged(&req, &only, "lines")
    });
    let r = s.get("/api/history?day=2026-11-27", &[]).await;
    assert_eq!(r.status, 200);
    r.assert_security_headers();
    assert_eq!(r.header("cache-control"), Some("no-store"));
    let h = r.json();
    let lines = h["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2302, "the day's, none from the days around it");
    assert_eq!(h["count"], 2302);
    assert_eq!(h["truncated"], false);
    assert_eq!(h["cap"], webapp::api::HISTORY_CAP);
    // The shape /api/stream's data has, and time order.
    assert_eq!(
        lines[0]["source"], "regisseur",
        "at a tie, regisseur is first"
    );
    assert_eq!(lines[0]["id"], lines[0]["event"]["id"]);
    let times: Vec<&str> = lines
        .iter()
        .map(|l| l["event"]["at"].as_str().unwrap())
        .collect();
    assert!(times.windows(2).all(|w| w[0] <= w[1]), "ordered by time");
    assert!(
        lines
            .iter()
            .any(|l| l["source"] == "mime" && l["event"]["outcome"] == "refused")
    );
    // barre's refusals of the day, from its record.
    let b = &h["barre"];
    assert_eq!(b["available"], true);
    // b3 and the day's dns refusal, not its allowed lookups.
    let ids: Vec<&str> = b["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["b3", "d1"]);
    assert_eq!(b["lines"][0]["source"], "barre");
    assert!(
        b["since"].is_null() && b["note"].is_null(),
        "it's a record now"
    );
    // Pages, not one call per line: 3 pages of the day, the last short.
    assert_eq!(*asked_r.lock().unwrap(), 3);
    assert_eq!(*asked_m.lock().unwrap(), 1);
    assert_eq!(*asked_b.lock().unwrap(), 1);
}

#[tokio::test]
async fn history_refuses_a_bad_day_and_says_when_a_tool_is_down() {
    let s = start("history-bad", &[]).await;
    for q in [
        "",
        "?day=",
        "?day=2026-13-01",
        "?day=2026-02-30",
        "?day=20261127",
        "?day=2026-11-27x",
        "?day=yesterday",
        "?day=2026-1-27",
    ] {
        let r = s.get(&format!("/api/history{q}"), &[]).await;
        assert_eq!(r.status, 400, "{q}");
        r.assert_security_headers();
    }
    // Wrong Host, as everywhere.
    let r = s
        .request("GET", "/api/history?day=2026-11-27", Some("evil.test"), &[])
        .await;
    assert_eq!(r.status, 403);
    // No sockets: 503 naming the tool.
    let r = s.get("/api/history?day=2026-11-27", &[]).await;
    assert_eq!(
        (r.status, r.json()["tool"].as_str()),
        (503, Some("regisseur"))
    );
    // Only barre down: the day is still given.
    fake(&s.sock("regisseur"), |req| paged(&req, &[], "events"));
    fake(&s.sock("mime"), |req| paged(&req, &[], "lines"));
    let r = s.get("/api/history?day=2026-11-27", &[]).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["barre"]["available"], false);
    assert_eq!(r.json()["count"], 0);
}

#[tokio::test]
async fn history_stops_at_its_cap_and_says_so() {
    let s = start("history-cap", &[]).await;
    let n = webapp::api::HISTORY_CAP as u32 + 5;
    let events: Vec<Value> = (0..n)
        .map(|i| {
            on(
                "2026-11-27T12:00:00Z",
                i + 1,
                json!({"event": "turn.started", "ticket": "t"}),
            )
        })
        .collect();
    fake(&s.sock("regisseur"), move |req| {
        paged(&req, &events, "events")
    });
    fake(&s.sock("mime"), |req| paged(&req, &[], "lines"));
    fake(&s.sock("barre"), |_| {
        Reply::Lines(vec![json!({"ok": true, "lines": []})])
    });
    let h = s.get("/api/history?day=2026-11-27", &[]).await.json();
    assert_eq!(h["truncated"], true);
    assert_eq!(h["count"], webapp::api::HISTORY_CAP);
}

#[tokio::test]
async fn a_tickets_events_come_from_what_the_app_holds() {
    let s = start_with_metrics("timeline").await;
    let m = Duration::from_secs(60);
    let events = vec![
        // From before #84: no `by`, `why`, `kind`, budget or token split.
        event_ago(
            "7000000000000000000000001",
            m * 50,
            json!({"event": "ticket.state", "ticket": "t1", "from": "ready", "to": "in-flight"}),
        ),
        event_ago(
            "7000000000000000000000002",
            m * 49,
            json!({"event": "agent.spawned", "ticket": "t1", "vm": "v1", "role": "worker"}),
        ),
        event_ago(
            "7000000000000000000000003",
            m * 48,
            json!({"event": "turn.ended", "ticket": "t1", "vm": "v1", "turn": 1, "seconds": 30, "tokens": 900}),
        ),
        event_ago(
            "7000000000000000000000004",
            m * 47,
            json!({"event": "not-ready", "ticket": "t1", "vm": "v1", "reason": "head"}),
        ),
        // After it, and another ticket's, and one that isn't the timeline's.
        event_ago(
            "7000000000000000000000005",
            m * 46,
            json!({"event": "ticket.seen", "ticket": "t1"}),
        ),
        event_ago(
            "7000000000000000000000006",
            m * 45,
            json!({"event": "turn.ended", "ticket": "t1", "vm": "v1", "turn": 2, "seconds": 12, "tokens": 100, "tokens_in": 10, "tokens_out": 20, "tokens_cache_write": 30, "tokens_cache_read": 40}),
        ),
        event_ago(
            "7000000000000000000000007",
            m * 44,
            json!({"event": "ticket.state", "ticket": "t2", "from": "ready", "to": "in-flight", "by": "regisseur", "why": "slot"}),
        ),
        event_ago(
            "7000000000000000000000008",
            m * 43,
            json!({"event": "message", "ticket": "t1", "type": "x"}),
        ),
        event_ago(
            "7000000000000000000000009",
            m * 42,
            json!({"event": "error", "ticket": "t1", "error": "GitHub 502"}),
        ),
    ];
    let asked = Arc::new(Mutex::new(Vec::new()));
    let asked2 = asked.clone();
    fake(&s.sock("regisseur"), move |req| {
        asked2
            .lock()
            .unwrap()
            .push(req["op"].as_str().unwrap().to_string());
        match req["op"].as_str().unwrap() {
            "show" if req["ticket"] == "nope" => {
                Reply::Lines(vec![json!({"ok": false, "error": "no ticket nope"})])
            }
            "show" => Reply::Lines(vec![
                json!({"ok": true, "ticket": {"ticket": req["ticket"]}}),
            ]),
            _ => paged(&req, &events, "events"),
        }
    });
    fake(&s.sock("mime"), |req| paged(&req, &[], "lines"));
    let mut body = Value::Null;
    for _ in 0..100 {
        let r = s.get("/api/tickets/t1/events", &[]).await;
        if r.status == 200 && r.json()["events"].as_array().unwrap().len() == 7 {
            body = r.json();
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let list = body["events"].as_array().expect("the events were held");
    let names: Vec<&str> = list.iter().map(|e| e["event"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "ticket.state",
            "agent.spawned",
            "turn.ended",
            "not-ready",
            "ticket.seen",
            "turn.ended",
            "error"
        ],
        "the timeline's events only, in order"
    );
    assert_eq!(body["ticket"], "t1");
    assert_eq!(body["truncated"], false);
    // An event from before #84 is given as recorded: what it lacks is absent, not made up.
    assert!(list[0].get("by").is_none() && list[0].get("why").is_none());
    assert_eq!(list[0]["to"], "in-flight");
    assert!(list[1].get("budget").is_none());
    assert!(list[2].get("tokens_in").is_none());
    assert_eq!(list[5]["tokens_cache_read"], 40);
    // Oldest first.
    let ids: Vec<&str> = list.iter().map(|e| e["id"].as_str().unwrap()).collect();
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
    // The other ticket's, and a ticket with no events.
    let r = s.get("/api/tickets/t2/events", &[]).await;
    assert_eq!(r.json()["events"].as_array().unwrap().len(), 1);
    let r = s.get("/api/tickets/quiet/events", &[]).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["events"], json!([]));
    // regisseur doesn't know it.
    let r = s.get("/api/tickets/nope/events", &[]).await;
    assert_eq!(r.status, 404);
    r.assert_security_headers();
    // A request reads no record: only `show`.
    let before = asked
        .lock()
        .unwrap()
        .iter()
        .filter(|o| *o != "show")
        .count();
    for _ in 0..5 {
        s.get("/api/tickets/t1/events", &[]).await;
    }
    assert_eq!(
        asked
            .lock()
            .unwrap()
            .iter()
            .filter(|o| *o != "show")
            .count(),
        before
    );
}

const NEW_TICKET: &str = r#"{"id":"fix-it","title":"Fix it","text":"Do.\n","state":"draft"}"#;

/// A regisseur that answers `write`, `queue` and `discard` as the real one does.
fn authoring(s: &Server) -> Sent {
    let sent: Sent = Arc::default();
    let seen = sent.clone();
    fake(&s.sock("regisseur"), move |req| {
        let op = req["op"].as_str().unwrap_or_default().to_string();
        seen.lock().unwrap().push(req.clone());
        Reply::Lines(vec![match op.as_str() {
            "write" if req["id"] == "used" => {
                json!({"ok": false, "error": "ticket used is in use already"})
            }
            "write" if req["role"] == "nobody" => {
                json!({"ok": false, "error": "the instance has no role nobody"})
            }
            "write" if !matches!(req["state"].as_str(), Some("draft" | "queued")) => {
                json!({"ok": false, "error": "a ticket is written as draft or queued"})
            }
            "queue" | "discard" if req["ticket"] == "run" => {
                json!({"ok": false, "error": "run isn't a draft"})
            }
            "add-follower" if req["lead"] == "idle" => {
                json!({"ok": false, "error": "idle isn't running: it has no agent to follow with"})
            }
            "add-follower" | "remove-follower" if req["ticket"] == "nope" => {
                json!({"ok": false, "error": "no ticket nope"})
            }
            "post-review" if req["ticket"] == "off" => json!({"ok": false,
                "error": "this instance doesn't post reviews: post_reviews isn't on in its [regisseur] section"}),
            "post-review" if req["ticket"] == "moved" => json!({"ok": false,
                "error": "the pull request has moved on since the review"}),
            "dismiss" if req["ticket"] == "q" => json!({"ok": false,
                "error": "01Q is a question: it is answered, not dismissed"}),
            "queue" | "discard" if req["ticket"] == "nope" => {
                json!({"ok": false, "error": "no ticket nope"})
            }
            _ => json!({"ok": true}),
        }])
    });
    sent
}

#[tokio::test]
async fn a_ticket_is_written_queued_and_discarded_through_regisseur() {
    let s = start("authoring", &[]).await;
    let sent = authoring(&s);
    let (t, own) = (s.token().await, s.own());
    let r = s
        .post("/api/tickets", NEW_TICKET, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let r = s
        .post("/api/tickets/fix-it/queue", "{}", Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.json()["state"], "queued");
    let r = s
        .post("/api/tickets/fix-it/discard", "{}", Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let sent = sent.lock().unwrap();
    assert_eq!(
        sent[0],
        json!({"op": "write", "id": "fix-it", "title": "Fix it", "text": "Do.\n", "state": "draft"})
    );
    assert_eq!(sent[1], json!({"op": "queue", "ticket": "fix-it"}));
    assert_eq!(sent[2], json!({"op": "discard", "ticket": "fix-it"}));
}

#[tokio::test]
async fn regisseurs_reason_for_refusing_a_write_reaches_the_page() {
    let s = start("authoring-refused", &[]).await;
    authoring(&s);
    let (t, own) = (s.token().await, s.own());
    for (body, reason) in [
        (
            r#"{"id":"used","title":"x","text":"","state":"draft"}"#,
            "ticket used is in use already",
        ),
        (
            r#"{"id":"a","title":"x","text":"","role":"nobody","state":"draft"}"#,
            "the instance has no role nobody",
        ),
        (
            r#"{"id":"a","title":"x","text":"","state":"in-flight"}"#,
            "a ticket is written as draft or queued",
        ),
    ] {
        let r = s.post("/api/tickets", body, Some(&t), Some(&own)).await;
        assert_eq!(r.status, 422, "{body}");
        assert_eq!(r.json()["error"], reason);
        assert_eq!(r.json()["tool"], "regisseur");
    }
    let r = s
        .post("/api/tickets/run/queue", "{}", Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 409);
    assert_eq!(r.json()["error"], "run isn't a draft");
    let r = s
        .post("/api/tickets/nope/discard", "{}", Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 404);
}

#[tokio::test]
async fn a_ticket_write_needs_the_token_and_the_apps_own_origin() {
    let s = start("authoring-guard", &[]).await;
    let sent = authoring(&s);
    let t = s.token().await;
    let own = s.own();
    for path in [
        "/api/tickets",
        "/api/tickets/fix-it/queue",
        "/api/tickets/fix-it/discard",
    ] {
        let body = if path == "/api/tickets" {
            NEW_TICKET
        } else {
            "{}"
        };
        assert_eq!(s.post(path, body, None, Some(&own)).await.status, 403);
        assert_eq!(
            s.post(path, body, Some("0123"), Some(&own)).await.status,
            403
        );
        for origin in [None, Some("http://evil.example"), Some("null")] {
            let r = s.post(path, body, Some(&t), origin).await;
            assert_eq!(r.status, 403, "{path} {origin:?}");
        }
    }
    let r = s
        .post(
            "/api/tickets",
            r#"{"id":"a","title":"x","text":"","state":"draft","origin":"lead"}"#,
            Some(&t),
            Some(&own),
        )
        .await;
    assert_eq!(r.status, 400);
    assert!(sent.lock().unwrap().is_empty(), "nothing reached regisseur");
}

#[tokio::test]
async fn an_edit_of_a_proposed_draft_sends_no_origin_and_the_view_shows_it() {
    let s = start("authoring-origin", &[]).await;
    let sent = authoring(&s);
    let (t, own) = (s.token().await, s.own());
    // The edit is the form's: no origin in it, so regisseur keeps the file's.
    let r = s
        .post("/api/tickets", NEW_TICKET, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(sent.lock().unwrap()[0].get("origin").is_none());
    // And the human can't set one.
    let with = r#"{"id":"a","title":"x","text":"","state":"draft","origin":"worker:cfb213e9"}"#;
    assert_eq!(
        s.post("/api/tickets", with, Some(&t), Some(&own))
            .await
            .status,
        400
    );
    assert_eq!(sent.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_proposed_drafts_origin_reaches_the_page() {
    let s = start("origin-listing", &[]).await;
    fake(&s.sock("regisseur"), |_| {
        Reply::Lines(vec![json!({"ok": true, "ticket": {
            "ticket": "fix-it", "state": "draft", "agents": [],
            "origin": "worker:cfb213e9", "origin_ticket": "l3-propose",
        }})])
    });
    let r = s.get("/api/tickets/fix-it", &[]).await;
    assert_eq!(r.status, 200, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["ticket"]["origin"], "worker:cfb213e9");
    assert_eq!(v["ticket"]["origin_ticket"], "l3-propose");
}

#[tokio::test]
async fn a_ticket_of_sixty_kib_reaches_regisseur() {
    let s = start("authoring-big", &[]).await;
    let sent = authoring(&s);
    let (t, own) = (s.token().await, s.own());
    let text = "line \"quoted\"\n".repeat(4300); // about 60 KiB, more once JSON-encoded
    let body = json!({"id": "big", "title": "Big", "text": text, "state": "draft"}).to_string();
    assert!(body.len() > 60 << 10);
    let r = s.post("/api/tickets", &body, Some(&t), Some(&own)).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(
        sent.lock().unwrap()[0]["text"].as_str().unwrap().len(),
        text.len()
    );
}

// ---- Two instances ----

/// A fake regisseur of an instance, with these tickets, and a mime with the
/// question `Q1` of `vm` to the human; what is sent to the mime goes in the result.
fn instance_fakes(s: &Server, name: &'static str, ticket: &'static str, vm: &'static str) -> Sent {
    fake(&s.instance_sock(name, "regisseur"), move |req| {
        Reply::Lines(vec![match req["op"].as_str() {
            Some("ls") => json!({"ok": true, "tickets": [
                {"ticket": ticket, "agents": [{"role": "worker", "vm": vm}]}]}),
            _ => json!({"ok": true, "ticket": {"ticket": req["ticket"],
                "agents": [{"role": "worker", "vm": vm}]}}),
        }])
    });
    let sent: Sent = Arc::default();
    let seen = sent.clone();
    fake(&s.instance_sock(name, "mime"), move |req| {
        if req["op"] == "send" {
            seen.lock().unwrap().push(req);
            return Reply::Lines(vec![json!({"ok": true, "id": "A1"})]);
        }
        Reply::Lines(vec![json!({"ok": true, "lines": [
            q("Q1", &format!("worker:{vm}"), "human", "question")]})])
    });
    sent
}

#[tokio::test]
async fn each_instance_shows_its_own_tickets_and_the_names_are_listed() {
    let s = start_two("two-tickets", false).await;
    instance_fakes(&s, "a", "ta", "vmA");
    instance_fakes(&s, "b", "tb", "vmB");
    let r = s.get("/api/instances", &[]).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["instances"], json!(["a", "b"]));
    let ids = |r: Response| -> Vec<String> {
        assert_eq!(r.status, 200);
        r.json()["tickets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["ticket"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(ids(s.get("/api/i/a/tickets", &[]).await), ["ta"]);
    assert_eq!(ids(s.get("/api/i/b/tickets", &[]).await), ["tb"]);
    // The session is the app's, at the top.
    assert_eq!(s.get("/api/session", &[]).await.status, 200);
}

#[tokio::test]
async fn an_unknown_instance_is_a_404_that_names_none() {
    let s = start_two("two-unknown", false).await;
    for path in [
        "/api/i/c/tickets",
        "/api/i/C/tickets",
        "/api/i/../tickets",
        "/api/i/c/stream",
    ] {
        let r = s.get(path, &[]).await;
        assert_eq!(r.status, 404, "{path}");
        assert_eq!(r.json()["error"], "no such instance");
        assert!(
            !r.body.contains("\"a\"") && !r.body.contains("\"b\""),
            "{}",
            r.body
        );
        r.assert_security_headers();
    }
    let t = s.token().await;
    let r = s
        .post(
            "/api/i/c/stop",
            r#"{"ticket":"t1"}"#,
            Some(&t),
            Some(&s.own()),
        )
        .await;
    assert_eq!(r.status, 404);
    // A known instance's route that doesn't exist.
    assert_eq!(s.get("/api/i/a/nothing", &[]).await.status, 404);
}

#[tokio::test]
async fn a_write_reaches_only_the_instance_in_its_path() {
    let s = start_two("two-write", false).await;
    let sent_a = instance_fakes(&s, "a", "t1", "vmA");
    let sent_b = instance_fakes(&s, "b", "t1", "vmB");
    let t = s.token().await;
    let own = s.own();
    // b's question is from b's agent: the same ticket id and question id in a don't matter.
    let r = s
        .post("/api/i/b/answer", ANSWER, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(sent_a.lock().unwrap().is_empty(), "nothing reached a");
    let b = sent_b.lock().unwrap().clone();
    assert_eq!(b.len(), 1);
    assert_eq!(b[0]["to"], "worker:vmB");
    // No route takes the instance from the body or a header.
    let with_body = r#"{"ticket":"t1","question":"Q1","text":"x","instance":"a"}"#;
    let r = s
        .post("/api/i/b/answer", with_body, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 400);
    let r = s
        .request(
            "POST",
            "/api/i/a/stop",
            Some(&s.addr),
            &[("Origin", &own), ("X-Instance", "b")],
        )
        .await;
    assert_eq!(
        r.status, 403,
        "no token: the write is refused whatever the header says"
    );
    assert!(sent_a.lock().unwrap().is_empty());
    assert_eq!(sent_b.lock().unwrap().len(), 1);
    // The checks are shared: a foreign origin or no token is refused for either.
    for path in ["/api/i/a/answer", "/api/i/b/note"] {
        let r = s
            .post(path, ANSWER, Some(&t), Some("http://evil.test"))
            .await;
        assert_eq!(r.status, 403, "{path}");
        let r = s.post(path, ANSWER, None, Some(&own)).await;
        assert_eq!(r.status, 403, "{path}");
    }
}

#[tokio::test]
async fn the_old_routes_are_refused_with_two_instances_and_name_none() {
    let s = start_two("two-old", false).await;
    instance_fakes(&s, "a", "ta", "vmA");
    instance_fakes(&s, "b", "tb", "vmB");
    let t = s.token().await;
    for path in [
        "/api/tickets",
        "/api/tickets/t1",
        "/api/tickets/t1/messages",
        "/api/types",
        "/api/instance",
        "/api/metrics",
        "/api/history?day=2026-11-27",
        "/api/stream",
        "/api/egress",
        "/api/egress/stream",
    ] {
        let r = s.get(path, &[]).await;
        assert_eq!(r.status, 400, "{path}");
        assert!(
            r.json()["error"]
                .as_str()
                .unwrap()
                .contains("/api/i/<name>/")
        );
        assert!(
            !r.body.contains("\"a\"") && !r.body.contains("\"b\""),
            "{}",
            r.body
        );
    }
    let r = s
        .post("/api/answer", ANSWER, Some(&t), Some(&s.own()))
        .await;
    assert_eq!(r.status, 400);
    // Not a route at all: still a 404.
    assert_eq!(s.get("/api/nothing", &[]).await.status, 404);
}

#[tokio::test]
async fn the_old_routes_answer_for_the_one_instance() {
    let s = start("one-old", &[]).await;
    let sent = instance_fakes(&s, "main", "t1", "vmA");
    let (old, new) = (
        s.get("/api/tickets", &[]).await,
        s.get("/api/i/main/tickets", &[]).await,
    );
    assert_eq!((old.status, new.status), (200, 200));
    assert_eq!(old.json(), new.json());
    assert_eq!(
        s.get("/api/instances", &[]).await.json()["instances"],
        json!(["main"])
    );
    let t = s.token().await;
    let r = s
        .post("/api/answer", ANSWER, Some(&t), Some(&s.own()))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(sent.lock().unwrap().len(), 1);
}

/// barre's lines: of a's VM, of b's, and of one nobody's.
fn barre_lines() -> Vec<Value> {
    let at = webapp::metrics::iso(webapp::metrics::now_ms() - 60_000);
    [
        ("B1", "vmB"),
        ("B2", "vmA"),
        ("B3", "byhand"),
        ("B4", "vmB"),
        ("B5", "vmA"),
    ]
    .iter()
    .map(|(id, vm)| {
        json!({"id": id, "at": at, "vm": vm, "decision": "refuse", "event": "dns",
                   "name": format!("{vm}.example"), "reason": "name not allowed"})
    })
    .collect()
}

fn fake_barre(s: &Server) {
    let lines = barre_lines();
    fake(&s.sock("barre"), move |req| match req["op"].as_str() {
        Some("recent") => {
            let vm = req["vm"].as_str();
            let l: Vec<&Value> = lines
                .iter()
                .filter(|l| vm.is_none_or(|v| l["vm"] == v))
                .collect();
            Reply::Lines(vec![json!({"ok": true, "lines": l})])
        }
        Some("follow") => {
            let vm = req["vm"].as_str();
            let l: Vec<Value> = lines
                .iter()
                .filter(|l| vm.is_none_or(|v| l["vm"] == v))
                .cloned()
                .collect();
            follow(&req, &l)
        }
        _ => paged(&req, &lines, "lines"),
    });
}

/// The `vm`s of the barre events of a stream, until `n` have come.
async fn barre_vms(ev: &mut Events, n: usize) -> Vec<String> {
    let mut got = Vec::new();
    while got.len() < n {
        let e = ev.next().await;
        if e.name.as_deref() == Some("barre") {
            got.push(e.data["event"]["vm"].as_str().unwrap().to_string());
        }
    }
    got
}

#[tokio::test]
async fn barres_lines_of_the_other_instances_vms_never_show() {
    let s = start_two("two-barre", true).await;
    fake_barre(&s);
    fake(&s.instance_sock("a", "mime"), |_| {
        Reply::Lines(vec![json!({"ok": true, "lines": []})])
    });
    own_vms(&s, "a", &["vmA"]).await;
    own_vms(&s, "b", &["vmB"]).await;
    let lines = |r: &Response| -> Vec<String> {
        r.json()["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["vm"].as_str().unwrap().to_string())
            .collect()
    };
    // Egress: its VMs' lines, and a VM of the other instance is a 404.
    let r = s.get("/api/i/a/egress", &[]).await;
    assert_eq!(lines(&r), ["vmA", "vmA"]);
    let r = s.get("/api/i/b/egress?n=1", &[]).await;
    assert_eq!(lines(&r), ["vmB"], "n counts the instance's lines");
    assert_eq!(s.get("/api/i/a/egress?vm=vmA", &[]).await.status, 200);
    for p in [
        "/api/i/a/egress?vm=vmB",
        "/api/i/a/egress?vm=byhand",
        "/api/i/b/egress?vm=vmA",
        "/api/i/a/egress/stream?vm=vmB",
    ] {
        assert_eq!(s.get(p, &[]).await.status, 404, "{p}");
    }
    // The stream, with or without a VM.
    let mut ev = s
        .stream("/api/i/a/stream", &[("Last-Event-ID", "b=B0")])
        .await;
    assert_eq!(barre_vms(&mut ev, 2).await, ["vmA", "vmA"]);
    let mut ev = s
        .stream("/api/i/b/egress/stream", &[("Last-Event-ID", "B0")])
        .await;
    assert_eq!(barre_vms(&mut ev, 2).await, ["vmB", "vmB"]);
    // Counts.
    let now = webapp::metrics::now_ms();
    let counts = |inst: &str| {
        s.get(
            format!(
                "/api/i/{inst}/egress?since={}&until={now}&bucket=3600000",
                now - 7_200_000
            )
            .leak(),
            &[],
        )
    };
    let text = counts("a").await.body;
    assert!(
        text.contains("vmA.example") && !text.contains("vmB.example"),
        "{text}"
    );
    assert!(!text.contains("byhand"), "{text}");
    // Metrics: the refusals listed.
    let mut refused = Vec::new();
    for _ in 0..100 {
        let r = s.get("/api/i/a/metrics", &[]).await.json();
        refused = r["refusals"]["barre"]["list"]
            .as_array()
            .map(|l| {
                l.iter()
                    .map(|x| x["vm"].as_str().unwrap().to_string())
                    .collect()
            })
            .unwrap_or_default();
        if !refused.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        !refused.is_empty() && refused.iter().all(|v| v == "vmA"),
        "{refused:?}"
    );
    // History.
    let today = webapp::metrics::day_of(webapp::metrics::now_ms() - 60_000);
    let h = s
        .get(&format!("/api/i/a/history?day={today}"), &[])
        .await
        .json();
    let vms: Vec<&str> = h["barre"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["event"]["vm"].as_str().unwrap())
        .collect();
    assert_eq!(vms, ["vmA", "vmA"]);
}

// ---- Rooms ----

/// A fake mime with two rooms, `ticket:t1` (a question open, the human may answer and note) and
/// `ticket:t2` (closed); a post is kept in the returned list and answered with `reply`.
fn roomy(s: &Server, reply: Value) -> Sent {
    let sent: Sent = Arc::default();
    let seen = sent.clone();
    fake(&s.sock("mime"), move |req| match req["op"].as_str() {
        Some("rooms") => Reply::Lines(vec![json!({"ok": true, "rooms": [
            {"name": "ticket:t1", "created": "2026-12-01T10:00:00Z", "closed": false, "members": {
                "worker:vmA": {"post": ["question", "progress"], "read": true, "wake": ["answer"]},
                "human": {"post": ["answer", "note"], "read": true, "wake": []}}},
            {"name": "ticket:t2", "created": "2026-12-01T10:00:00Z", "closed": true, "members": {}},
        ]})]),
        Some("send") => {
            seen.lock().unwrap().push(req);
            Reply::Lines(vec![reply.clone()])
        }
        _ => {
            let post = |id: &str, from: &str, ty: &str, to: &str| {
                json!({"id": id, "at": format!("2026-12-01T10:0{}:00Z", &id[1..]), "from": from,
                       "to": to, "type": ty, "body": {"text": id}})
            };
            let mut a2 = post("M4", "human", "answer", "room:ticket:t1");
            a2["re"] = json!("M3");
            paged(
                &req,
                &[
                    post("M1", "worker:vmA", "question", "room:ticket:t1"),
                    post("M2", "system", "task", "worker:vmA"),
                    post("M3", "worker:vmA", "question", "room:ticket:t1"),
                    a2,
                    post("M5", "worker:vmA", "progress", "room:ticket:t2"),
                ],
                "lines",
            )
        }
    });
    sent
}

async fn rooms_when(s: &Server, ready: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..100 {
        let r = s.get("/api/rooms", &[]).await;
        assert_eq!(r.status, 200, "{}", r.body);
        let rooms = r.json()["rooms"].clone();
        if ready(&rooms) {
            return rooms;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the rooms never had what the test waits for");
}

#[tokio::test]
async fn rooms_lists_each_with_the_humans_rights_and_what_waits() {
    let s = start_with_metrics("rooms").await;
    roomy(&s, json!({"ok": true, "id": "P1"}));
    let rooms = rooms_when(&s, |r| r[0]["last"] == "2026-12-01T10:04:00Z").await;
    assert_eq!(rooms.as_array().unwrap().len(), 2);
    let t1 = &rooms[0];
    assert_eq!(t1["name"], "ticket:t1");
    assert_eq!(t1["human"]["post"], json!(["answer", "note"]));
    assert_eq!(t1["members"]["worker:vmA"]["read"], true);
    assert_eq!(t1["closed"], false);
    assert_eq!(t1["last"], "2026-12-01T10:04:00Z");
    // M3 was answered by `re`; M1 was not (an answer that names one leaves the others open).
    assert_eq!(t1["waiting"]["message"], "M1");
    assert_eq!(t1["waiting"]["type"], "question");
    assert_eq!(rooms[1]["closed"], true);
    assert!(rooms[1]["waiting"].is_null());
    assert!(rooms[1]["human"].is_null());
}

#[tokio::test]
async fn rooms_answer_from_what_the_app_holds_and_follow_keeps_them_current() {
    let s = start_with_metrics("rooms-held").await;
    let rooms_op = json!({"ok": true, "rooms": [
        {"name": "ticket:t1", "closed": false, "members": {"human": {"post": ["answer"], "read": true}}}]});
    let post = |id: &str, ty: &str, from: &str, at: &str| json!({"id": id, "at": at, "from": from, "to": "room:ticket:t1", "type": ty, "body": {"text": id}});
    let first = post(
        "7000000000000000000000001",
        "question",
        "worker:vmA",
        &webapp::metrics::iso(webapp::metrics::now_ms() - 3_600_000),
    );
    let second = post(
        "7000000000000000000000002",
        "progress",
        "worker:vmA",
        "2099-01-01T00:00:00Z",
    );
    let calls = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen = calls.clone();
    fake(&s.sock("mime"), move |req| {
        seen.lock().unwrap().push(req.clone());
        if req["op"] == "rooms" {
            return Reply::Lines(vec![rooms_op.clone()]);
        }
        // The first read finds one post; the follow, once it is open, brings another.
        let lines = if req["op"] == "follow" {
            vec![first.clone(), second.clone()]
        } else {
            vec![first.clone()]
        };
        paged(&req, &lines, "lines")
    });
    let rooms = rooms_when(&s, |r| r[0]["last"] == "2099-01-01T00:00:00Z").await;
    assert_eq!(rooms[0]["waiting"]["message"], "7000000000000000000000001");
    let logs = |c: &Mutex<Vec<Value>>| {
        c.lock()
            .unwrap()
            .iter()
            .filter(|r| r["op"] == "log")
            .count()
    };
    let before = logs(&calls);
    for _ in 0..5 {
        assert_eq!(s.get("/api/rooms", &[]).await.status, 200);
    }
    assert_eq!(logs(&calls), before, "a request reads no record");
}

#[tokio::test]
async fn a_room_proposal_waits_until_the_human_answers() {
    let posts = |extra: Vec<Value>| {
        let mut v = vec![
            json!({"id": "M1", "from": "lead:vmA", "to": "room:r", "type": "propose-review", "body": {}}),
        ];
        v.extend(extra);
        v
    };
    let w = |p: &[Value]| webapp::api::room_waits(p, |_| true);
    assert_eq!(w(&posts(vec![])).unwrap()["message"], "M1");
    let answer = json!({"id": "M2", "from": "human", "to": "room:r", "type": "answer", "body": {}});
    assert!(w(&posts(vec![answer])).is_none());
    let note = json!({"id": "M2", "from": "human", "to": "room:r", "type": "note", "body": {}});
    assert!(
        w(&posts(vec![note])).is_none(),
        "a note closes a proposed review"
    );
    let mut refused =
        json!({"id": "M2", "from": "human", "to": "room:r", "type": "answer", "body": {}});
    refused["outcome"] = json!("refused");
    assert!(w(&posts(vec![refused])).is_some());
}

#[tokio::test]
async fn a_proposed_review_stops_waiting_once_acted_on_or_overtaken() {
    use webapp::api::{review_stands, room_waits};
    let pr = "https://github.com/o/r/pull/7";
    let review = json!({"id": "M2", "from": "lead:vmA", "to": "room:r", "type": "propose-review",
                        "pull_request": pr, "body": {}});
    let question =
        json!({"id": "M1", "from": "lead:vmA", "to": "room:r", "type": "question", "body": {}});
    let ls = |state: &str| vec![json!({"ticket": "w", "state": state, "pull_request": pr})];
    let waits = |posts: &[Value], tickets: &[Value], ready: Option<&str>| {
        room_waits(posts, |q| review_stands(q, Some(tickets), ready, false)).is_some()
    };
    let posts = std::slice::from_ref(&review);
    assert!(waits(posts, &ls("review"), None), "it waits");
    assert!(!waits(posts, &ls("done"), None), "its ticket is done");
    assert!(
        !waits(posts, &ls("in-flight"), None),
        "its ticket is back in flight"
    );
    assert!(!waits(posts, &[], None), "its ticket is no longer listed");
    assert!(
        !waits(posts, &ls("review"), Some("M3")),
        "a later ready-for-review"
    );
    assert!(
        waits(posts, &ls("review"), Some("M1")),
        "an earlier one doesn't count"
    );
    let note = json!({"id": "M3", "from": "human", "to": "room:r", "type": "note", "body": {}});
    assert!(
        !waits(&[review.clone(), note.clone()], &ls("review"), None),
        "the human noted"
    );
    let before = [note, review.clone()];
    assert!(
        waits(&before, &ls("review"), None),
        "a note before it closes nothing"
    );
    // Posted through regisseur: it no longer waits, though its ticket is still in review.
    assert!(room_waits(posts, |q| review_stands(q, Some(&ls("review")), None, true)).is_none());
    // A question waits until answered, whatever the tickets say.
    assert!(waits(std::slice::from_ref(&question), &[], None));
    let answer = json!({"id": "M4", "from": "human", "to": "room:r", "type": "answer", "body": {}});
    assert!(!waits(&[question, answer], &[], None));
}

#[tokio::test]
async fn a_rooms_messages_are_its_posts_oldest_first() {
    let s = start("room-messages", &[]).await;
    roomy(&s, json!({"ok": true, "id": "P1"}));
    let r = s.get("/api/rooms/ticket:t1/messages", &[]).await;
    assert_eq!(r.status, 200, "{}", r.body);
    let body = r.json();
    let ids: Vec<&str> = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["M1", "M3", "M4"]);
    assert_eq!(r.json()["complete"], true);
    // Not a room's name.
    for bad in ["Ticket:T1", "..", "a..b", "a%20b", "-x"] {
        let r = s.get(&format!("/api/rooms/{bad}/messages"), &[]).await;
        assert!(r.status == 400 || r.status == 404, "{bad}: {}", r.status);
    }
    assert_eq!(
        s.get("/api/rooms/Ticket:T1/messages", &[]).await.status,
        400
    );
}

#[tokio::test]
async fn a_post_to_a_room_goes_through_the_viewer_as_the_human() {
    let s = start("room-post", &[]).await;
    let sent = roomy(&s, json!({"ok": true, "id": "P1"}));
    let t = s.token().await;
    let own = s.own();
    let body = r#"{"type":"answer","text":"Yes","re":"M1","refs":["https://example.com/x"]}"#;
    let r = s
        .post("/api/rooms/ticket:t1/messages", body, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.json()["id"], "P1");
    assert_eq!(
        sent.lock().unwrap()[0],
        json!({"op": "send", "type": "answer", "to": "room:ticket:t1", "refs": ["https://example.com/x"], "re": "M1", "body": {"text": "Yes"}})
    );
}

/// The page encodes a room's name in the path (`encodeURIComponent`), so the
/// `:` comes as `%3A`: both routes take it as the name.
#[tokio::test]
async fn a_rooms_name_encoded_as_the_page_sends_it_works() {
    let s = start("room-encoded", &[]).await;
    let sent = roomy(&s, json!({"ok": true, "id": "P1"}));
    let r = s.get("/api/rooms/ticket%3At1/messages", &[]).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.json()["room"], "ticket:t1");
    let t = s.token().await;
    let own = s.own();
    let r = s
        .post(
            "/api/rooms/ticket%3At1/messages",
            r#"{"type":"answer","text":"Yes"}"#,
            Some(&t),
            Some(&own),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(sent.lock().unwrap()[0]["to"], "room:ticket:t1");
    // An encoded slash stays in its segment, and is refused as a name.
    assert_eq!(
        s.get("/api/rooms/ticket%2Ft1/messages", &[]).await.status,
        400
    );
}

#[tokio::test]
async fn a_post_to_a_room_needs_the_token_and_the_apps_origin() {
    let s = start("room-post-guard", &[]).await;
    let sent = roomy(&s, json!({"ok": true, "id": "P1"}));
    let t = s.token().await;
    let own = s.own();
    let body = r#"{"type":"note","text":"hi"}"#;
    let path = "/api/rooms/ticket:t1/messages";
    assert_eq!(s.post(path, body, None, Some(&own)).await.status, 403);
    assert_eq!(
        s.post(path, body, Some("0123"), Some(&own)).await.status,
        403
    );
    for origin in [None, Some("http://evil.example")] {
        assert_eq!(s.post(path, body, Some(&t), origin).await.status, 403);
    }
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_post_to_a_bad_name_or_with_a_bad_body_is_refused() {
    let s = start("room-post-bad", &[]).await;
    let sent = roomy(&s, json!({"ok": true, "id": "P1"}));
    let t = s.token().await;
    let own = s.own();
    let ok = r#"{"type":"note","text":"hi"}"#;
    let r = s
        .post("/api/rooms/Not_A_Room/messages", ok, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 400);
    let r = s
        .post("/api/rooms/a..b/messages", ok, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 400);
    for body in [
        r#"{"type":"note","text":"  "}"#,
        r#"{"type":"note"}"#,
        r#"{"type":"Note","text":"hi"}"#,
        r#"{"type":"note","text":"hi","re":"x y"}"#,
        r#"{"type":"note","text":"hi","to":"worker:vmA"}"#,
        r#"{"type":"note","text":"hi","as":"system"}"#,
    ] {
        let r = s
            .post("/api/rooms/ticket:t1/messages", body, Some(&t), Some(&own))
            .await;
        assert_eq!(r.status, 400, "{body}: {}", r.body);
    }
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn mimes_refusal_of_a_room_post_is_a_422_with_its_reason() {
    let s = start("room-post-refused", &[]).await;
    let why = "human may not post progress in ticket:t1";
    roomy(&s, json!({"ok": false, "error": why}));
    let t = s.token().await;
    let r = s
        .post(
            "/api/rooms/ticket:t1/messages",
            r#"{"type":"progress","text":"x"}"#,
            Some(&t),
            Some(&s.own()),
        )
        .await;
    assert_eq!(r.status, 422);
    assert_eq!(r.json()["error"], why);
    assert_eq!(r.json()["tool"], "mime");
}

#[tokio::test]
async fn follow_and_unfollow_go_to_regisseur_with_the_lead_and_its_refusals_come_back() {
    let s = start("follow-routes", &[]).await;
    let sent = authoring(&s);
    let (t, own) = (s.token().await, s.own());
    let r = s
        .post(
            "/api/tickets/w-1/follow",
            r#"{"lead":"lead-1"}"#,
            Some(&t),
            Some(&own),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.json(), json!({"ticket": "w-1", "lead": "lead-1"}));
    let r = s
        .post(
            "/api/tickets/w-1/unfollow",
            r#"{"lead":"lead-1"}"#,
            Some(&t),
            Some(&own),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    {
        let sent = sent.lock().unwrap();
        assert_eq!(
            sent[0],
            json!({"op": "add-follower", "ticket": "w-1", "lead": "lead-1"})
        );
        assert_eq!(
            sent[1],
            json!({"op": "remove-follower", "ticket": "w-1", "lead": "lead-1"})
        );
    }
    // Regisseur's reason reaches the page: a refusal is 409, an unknown ticket 404.
    let r = s
        .post(
            "/api/tickets/w-1/follow",
            r#"{"lead":"idle"}"#,
            Some(&t),
            Some(&own),
        )
        .await;
    assert_eq!(r.status, 409);
    assert_eq!(
        r.json()["error"],
        "idle isn't running: it has no agent to follow with"
    );
    let r = s
        .post(
            "/api/tickets/nope/follow",
            r#"{"lead":"lead-1"}"#,
            Some(&t),
            Some(&own),
        )
        .await;
    assert_eq!(r.status, 404);
    // A body that isn't `{lead}`, and a lead that isn't an id, never reach regisseur.
    let before = sent.lock().unwrap().len();
    for body in [
        "{}",
        r#"{"lead":"lead-1","x":1}"#,
        r#"{"lead":"../x"}"#,
        r#"{"lead":""}"#,
    ] {
        let r = s
            .post("/api/tickets/w-1/follow", body, Some(&t), Some(&own))
            .await;
        assert_eq!(r.status, 400, "{body}");
    }
    // The token and the app's own origin, as for every write.
    for path in ["/api/tickets/w-1/follow", "/api/tickets/w-1/unfollow"] {
        let body = r#"{"lead":"lead-1"}"#;
        assert_eq!(s.post(path, body, None, Some(&own)).await.status, 403);
        assert_eq!(
            s.post(path, body, Some("0123"), Some(&own)).await.status,
            403
        );
        for origin in [None, Some("http://evil.example"), Some("null")] {
            assert_eq!(
                s.post(path, body, Some(&t), origin).await.status,
                403,
                "{path} {origin:?}"
            );
        }
    }
    assert_eq!(
        sent.lock().unwrap().len(),
        before,
        "nothing more reached regisseur"
    );
}

#[tokio::test]
async fn post_review_goes_to_regisseur_and_its_reasons_come_back_as_422() {
    let s = start("post-review-route", &[]).await;
    let sent = authoring(&s);
    let (t, own) = (s.token().await, s.own());
    let body = r#"{"proposal":"01P00000000000000000000001","verdict":"changes","text":"Fix it."}"#;
    let r = s
        .post("/api/tickets/w-1/post-review", body, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.json()["verdict"], "changes");
    assert_eq!(
        sent.lock().unwrap()[0],
        json!({"op": "post-review", "ticket": "w-1", "proposal": "01P00000000000000000000001",
            "verdict": "changes", "text": "Fix it."})
    );
    // An instance that doesn't turn it on, and a head that moved: regisseur's words.
    for (id, why) in [("off", "doesn't post reviews"), ("moved", "moved on")] {
        let r = s
            .post(
                &format!("/api/tickets/{id}/post-review"),
                body,
                Some(&t),
                Some(&own),
            )
            .await;
        assert_eq!(r.status, 422, "{}", r.body);
        assert!(
            r.json()["error"].as_str().unwrap().contains(why),
            "{}",
            r.body
        );
        assert_eq!(r.json()["tool"], "regisseur");
    }
    // A body that isn't the three fields, or a proposal that isn't an id, never reaches it.
    let before = sent.lock().unwrap().len();
    for bad in [
        "{}",
        r#"{"proposal":"01P00000000000000000000001","verdict":"changes","text":"x","y":1}"#,
        r#"{"proposal":"../x","verdict":"changes","text":"x"}"#,
    ] {
        let r = s
            .post("/api/tickets/w-1/post-review", bad, Some(&t), Some(&own))
            .await;
        assert_eq!(r.status, 400, "{bad}");
    }
    assert_eq!(sent.lock().unwrap().len(), before);
    // The token and the app's own origin, as for every write.
    let path = "/api/tickets/w-1/post-review";
    assert_eq!(s.post(path, body, None, Some(&own)).await.status, 403);
    assert_eq!(
        s.post(path, body, Some(&t), Some("http://evil.example"))
            .await
            .status,
        403
    );
    assert_eq!(s.get(path, &[]).await.status, 405);
}

#[tokio::test]
async fn dismiss_goes_to_regisseur_and_its_reasons_come_back_as_422() {
    let s = start("dismiss-route", &[]).await;
    let sent = authoring(&s);
    let (t, own) = (s.token().await, s.own());
    let body = r#"{"message":"01P00000000000000000000001"}"#;
    let r = s
        .post("/api/tickets/w-1/dismiss", body, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(
        sent.lock().unwrap()[0],
        json!({"op": "dismiss", "ticket": "w-1", "message": "01P00000000000000000000001"})
    );
    let r = s
        .post("/api/tickets/q/dismiss", body, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert!(r.json()["error"].as_str().unwrap().contains("answered"));
    let before = sent.lock().unwrap().len();
    for bad in ["{}", r#"{"message":"../x"}"#, r#"{"message":"01P","y":1}"#] {
        let r = s
            .post("/api/tickets/w-1/dismiss", bad, Some(&t), Some(&own))
            .await;
        assert_eq!(r.status, 400, "{bad}");
    }
    assert_eq!(sent.lock().unwrap().len(), before);
    let path = "/api/tickets/w-1/dismiss";
    assert_eq!(s.post(path, body, None, Some(&own)).await.status, 403);
    assert_eq!(s.get(path, &[]).await.status, 405);
}

const NEW_SCHEDULE: &str = r#"{"name":"qc","title":"Check {date}","text":"Look.\n","role":"worker","cron":"0 7 * * *","tz":"UTC","state":"queued","followed_by":"lead"}"#;

/// A regisseur that answers the schedule ops as the real one does.
fn scheduling(s: &Server) -> Sent {
    let sent: Sent = Arc::default();
    let seen = sent.clone();
    fake(&s.sock("regisseur"), move |req| {
        let op = req["op"].as_str().unwrap_or_default().to_string();
        seen.lock().unwrap().push(req.clone());
        Reply::Lines(vec![match op.as_str() {
            "schedules" => json!({"ok": true, "schedules": [
                {"name": "qc", "title": "Check {date}", "cron": "0 7 * * *", "tz": "UTC",
                 "state": "queued", "paused": false, "next": "2023-11-15T07:00:00Z", "runs": []}]}),
            "write-schedule" if req["cron"] == "0 7 * *" => {
                json!({"ok": false, "error": "schedule qc: cron \"0 7 * *\" must have five fields: minute hour day month weekday"})
            }
            "pause-schedule" | "resume-schedule" | "delete-schedule"
                if req["schedule"] == "nope" =>
            {
                json!({"ok": false, "error": "no schedule nope"})
            }
            _ => json!({"ok": true}),
        }])
    });
    sent
}

#[tokio::test]
async fn schedules_are_listed_written_paused_resumed_and_deleted_through_regisseur() {
    let s = start("schedules", &[]).await;
    let sent = scheduling(&s);
    let (t, own) = (s.token().await, s.own());
    let r = s.get("/api/schedules", &[]).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.json()["schedules"][0]["name"], "qc");
    assert!(r.json().get("ok").is_none());
    let r = s
        .post("/api/schedules", NEW_SCHEDULE, Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    for op in ["pause", "resume", "delete"] {
        let r = s
            .post(
                &format!("/api/schedules/qc/{op}"),
                "{}",
                Some(&t),
                Some(&own),
            )
            .await;
        assert_eq!(r.status, 200, "{op}: {}", r.body);
    }
    let sent = sent.lock().unwrap();
    assert_eq!(sent[0], json!({"op": "schedules"}));
    assert_eq!(
        sent[1],
        json!({"op": "write-schedule", "name": "qc", "title": "Check {date}", "text": "Look.\n",
            "cron": "0 7 * * *", "state": "queued", "role": "worker", "tz": "UTC",
            "followed_by": "lead"})
    );
    assert_eq!(sent[2], json!({"op": "pause-schedule", "schedule": "qc"}));
    assert_eq!(sent[3], json!({"op": "resume-schedule", "schedule": "qc"}));
    assert_eq!(sent[4], json!({"op": "delete-schedule", "schedule": "qc"}));
}

#[tokio::test]
async fn regisseurs_reason_for_refusing_a_schedule_reaches_the_page() {
    let s = start("schedules-refused", &[]).await;
    scheduling(&s);
    let (t, own) = (s.token().await, s.own());
    let bad = NEW_SCHEDULE.replace("0 7 * * *", "0 7 * *");
    let r = s.post("/api/schedules", &bad, Some(&t), Some(&own)).await;
    assert_eq!(r.status, 422);
    assert!(r.json()["error"].as_str().unwrap().contains("five fields"));
    assert_eq!(r.json()["tool"], "regisseur");
    let r = s
        .post("/api/schedules/nope/pause", "{}", Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 404);
    // A name that isn't one is refused before regisseur sees it.
    let r = s
        .post("/api/schedules/Bad_Name/pause", "{}", Some(&t), Some(&own))
        .await;
    assert_eq!(r.status, 404);
}

#[tokio::test]
async fn a_schedule_write_needs_the_token_and_the_apps_own_origin() {
    let s = start("schedules-guard", &[]).await;
    let sent = scheduling(&s);
    let t = s.token().await;
    let own = s.own();
    for (path, body) in [
        ("/api/schedules", NEW_SCHEDULE),
        ("/api/schedules/qc/pause", "{}"),
        ("/api/schedules/qc/delete", "{}"),
    ] {
        assert_eq!(s.post(path, body, None, Some(&own)).await.status, 403);
        for origin in [None, Some("http://evil.example")] {
            assert_eq!(s.post(path, body, Some(&t), origin).await.status, 403);
        }
    }
    // Fields a schedule doesn't have are refused, `paused` among them: a pause is its own op.
    let r = s
        .post(
            "/api/schedules",
            &NEW_SCHEDULE.replace("\"tz\"", "\"paused\":true,\"tz\""),
            Some(&t),
            Some(&own),
        )
        .await;
    assert_eq!(r.status, 400);
    assert!(sent.lock().unwrap().is_empty(), "nothing reached regisseur");
}
