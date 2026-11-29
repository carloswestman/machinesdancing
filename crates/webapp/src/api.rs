//! The routes (docs/design/web-app.md, The API). Reads only: `answer` and
//! `stop` come with W2.

use std::collections::BTreeSet;
use std::sync::Arc;

use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, StatusCode, Uri};
use serde_json::{Value, json};

use crate::sse::{self, Cursor, Source};
use crate::upstream::{Error, Upstream};
use crate::{App, Resp, assets, error_response, json_response};

/// Lines of mime's record asked for at a time, and the most pages looked
/// through for a ticket's messages.
const PAGE: usize = 10_000;
const PAGES: usize = 50;
/// How far back a stream without a `Last-Event-ID` starts.
const HISTORY: std::time::Duration = std::time::Duration::from_secs(3600);
/// What barre keeps.
const EGRESS_MAX: u64 = 5000;

pub async fn route(app: &Arc<App>, method: &Method, uri: &Uri, headers: &HeaderMap) -> Resp {
    if method != Method::GET {
        let mut r = error_response(StatusCode::METHOD_NOT_ALLOWED, "only GET is allowed");
        r.headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET"));
        return r;
    }
    let path = uri.path();
    if !path.starts_with("/api/") {
        return assets::serve(app, path);
    }
    let query = query(uri);
    let segments: Vec<&str> = path.trim_start_matches("/api/").split('/').collect();
    let mut r = match segments.as_slice() {
        ["tickets"] => tickets(app, &query).await,
        ["tickets", id] if valid_ticket(id) => ticket(app, id).await,
        ["tickets", id, "messages"] if valid_ticket(id) => messages(app, id).await,
        ["stream"] => stream(app, headers),
        ["egress"] => egress(app, &query).await,
        ["egress", "stream"] => egress_stream(app, &query, headers),
        _ => error_response(StatusCode::NOT_FOUND, "no such route"),
    };
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// Ticket ids are file names in the work repo; nothing else is looked up.
fn valid_ticket(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn query(uri: &Uri) -> Vec<(String, String)> {
    uri.query()
        .unwrap_or_default()
        .split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn param<'a>(query: &'a [(String, String)], name: &str) -> Option<&'a str> {
    query
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn strip_ok(mut v: Value) -> Value {
    if let Some(m) = v.as_object_mut() {
        m.remove("ok");
    }
    v
}

/// Says why a tool couldn't answer: its views say so, the others work.
fn tool_error(up: &Upstream, e: Error) -> Resp {
    let (status, message, available) = match e {
        Error::Unavailable(m) => (StatusCode::SERVICE_UNAVAILABLE, m, false),
        Error::Refused(m) if m.starts_with("no ticket") => (StatusCode::NOT_FOUND, m, true),
        Error::Refused(m) | Error::Protocol(m) => (StatusCode::BAD_GATEWAY, m, true),
    };
    json_response(
        status,
        &json!({"error": message, "tool": up.tool, "available": available}),
    )
}

async fn tool(call: impl Future<Output = Result<Value, Error>>, up: &Upstream) -> Resp {
    match call.await {
        Ok(v) => json_response(StatusCode::OK, &strip_ok(v)),
        Err(e) => tool_error(up, e),
    }
}

const FINISHED_DEFAULT: u64 = 20;
const FINISHED_MAX: u64 = 200;

/// regisseur's `ls`, with the finished tickets too: `finished` is how many,
/// 0 to 200, 20 by default.
async fn tickets(app: &App, query: &[(String, String)]) -> Resp {
    let finished = match param(query, "finished") {
        None => FINISHED_DEFAULT,
        Some(n) => match n.parse::<u64>() {
            Ok(n) if n <= FINISHED_MAX => n,
            _ => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "finished is a number from 0 to 200",
                );
            }
        },
    };
    tool(
        app.regisseur
            .call(&json!({"op": "ls", "finished": finished})),
        &app.regisseur,
    )
    .await
}

async fn ticket(app: &App, id: &str) -> Resp {
    tool(
        app.regisseur.call(&json!({"op": "show", "ticket": id})),
        &app.regisseur,
    )
    .await
}

/// The ticket's conversation: the record's lines to or from its agents'
/// endpoints (`ROLE:VM`), and those that name the ticket in their refs. A VM that's gone is
/// no longer known to regisseur, so what is found by it is what its refs
/// say (design, open question 6).
async fn messages(app: &App, id: &str) -> Resp {
    let shown = match app
        .regisseur
        .call(&json!({"op": "show", "ticket": id}))
        .await
    {
        Ok(v) => v,
        Err(e) => return tool_error(&app.regisseur, e),
    };
    // mime names an agent's endpoint `ROLE:VM`.
    let mut endpoints: BTreeSet<String> = shown["ticket"]["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| Some(format!("{}:{}", a["role"].as_str()?, a["vm"].as_str()?)))
        .collect();
    // A finished ticket lists no agents: its task in the record names them.
    let task_url = format!("/tickets/{id}.md");
    let mut found = Vec::new();
    let mut after: Option<String> = None;
    let mut complete = false;
    for _ in 0..PAGES {
        let mut req = json!({"op": "log", "limit": PAGE});
        if let Some(a) = &after {
            req["after"] = json!(a);
        }
        let reply = match app.mime.call(&req).await {
            Ok(v) => v,
            Err(e) => return tool_error(&app.mime, e),
        };
        let lines = reply["lines"].as_array().map_or(&[][..], |l| l.as_slice());
        for m in lines {
            if m["from"] == "system"
                && m["type"] == "task"
                && m["refs"].as_array().is_some_and(|r| {
                    r.iter()
                        .any(|r| r.as_str().is_some_and(|r| r.ends_with(&task_url)))
                })
                && let Some(to) = m["to"].as_str()
            {
                endpoints.insert(to.to_string());
            }
            let related = m["refs"]
                .as_array()
                .is_some_and(|r| r.iter().any(|r| r == id))
                || [&m["from"], &m["to"]]
                    .iter()
                    .any(|e| e.as_str().is_some_and(|e| endpoints.contains(e)));
            if related {
                found.push(m.clone());
            }
        }
        match lines.last().and_then(|l| l["id"].as_str()) {
            Some(last) if lines.len() >= PAGE => after = Some(last.to_string()),
            _ => {
                complete = true;
                break;
            }
        }
    }
    json_response(
        StatusCode::OK,
        &json!({"ticket": id, "messages": found, "complete": complete}),
    )
}

fn last_event_id(headers: &HeaderMap) -> Option<&str> {
    headers.get("last-event-id")?.to_str().ok()
}

/// regisseur's events and mime's records, merged. The id of an event is the
/// cursor after it: `r=<regisseur id>;m=<mime id>`.
fn stream(app: &Arc<App>, headers: &HeaderMap) -> Resp {
    let mut cursor = Cursor::new();
    for part in last_event_id(headers).unwrap_or_default().split(';') {
        match part.split_once('=') {
            Some(("r", id)) if sse::valid_id(id) => {
                cursor.insert("regisseur", id.to_string());
            }
            Some(("m", id)) if sse::valid_id(id) => {
                cursor.insert("mime", id.to_string());
            }
            _ => {}
        }
    }
    // Without a cursor, both start from the last hour, so a reload shows
    // the recent past. (Without `after`, regisseur's follow starts from now
    // and mime's from the record's start.)
    if last_event_id(headers).is_none() {
        cursor.insert("regisseur", sse::ulid_ago(HISTORY));
        cursor.insert("mime", sse::ulid_ago(HISTORY));
    }
    cursor.entry("mime").or_insert_with(sse::ulid_now);
    let sources = vec![
        Source {
            name: "regisseur",
            upstream: app.regisseur.clone(),
            request: Box::new(|after| after_request("follow", after, None)),
        },
        Source {
            name: "mime",
            upstream: app.mime.clone(),
            request: Box::new(|after| after_request("follow", after, None)),
        },
    ];
    sse::response(app, sources, cursor, |c| {
        let part =
            |k: &str, name: &str| c.get(name).map_or(String::new(), |id| format!("{k}={id}"));
        format!("{};{}", part("r", "regisseur"), part("m", "mime"))
    })
}

fn after_request(op: &str, after: Option<&str>, vm: Option<&str>) -> Value {
    let mut req = json!({"op": op});
    if let Some(a) = after {
        req["after"] = json!(a);
    }
    if let Some(vm) = vm {
        req["vm"] = json!(vm);
    }
    req
}

fn valid_vm(vm: &str) -> bool {
    !vm.is_empty()
        && vm.len() <= 64
        && vm
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

/// `vm` and, with `n`, how many lines; a bad value is the caller's error.
fn vm_param(query: &[(String, String)]) -> Result<Option<String>, &'static str> {
    match param(query, "vm") {
        None => Ok(None),
        Some(vm) if valid_vm(vm) => Ok(Some(vm.to_string())),
        Some(_) => Err("vm isn't a VM id"),
    }
}

async fn egress(app: &App, query: &[(String, String)]) -> Resp {
    let vm = match vm_param(query) {
        Ok(vm) => vm,
        Err(e) => return error_response(StatusCode::BAD_REQUEST, e),
    };
    let mut req = json!({"op": "recent"});
    if let Some(vm) = vm {
        req["vm"] = json!(vm);
    }
    if let Some(n) = param(query, "n") {
        match n.parse::<u64>() {
            Ok(n) if (1..=EGRESS_MAX).contains(&n) => req["n"] = json!(n),
            _ => return error_response(StatusCode::BAD_REQUEST, "n is a number from 1 to 5000"),
        }
    }
    tool(app.barre.call(&req), &app.barre).await
}

/// barre's `follow`, of one VM or all; the id of an event is barre's line id.
fn egress_stream(app: &Arc<App>, query: &[(String, String)], headers: &HeaderMap) -> Resp {
    let vm = match vm_param(query) {
        Ok(vm) => vm,
        Err(e) => return error_response(StatusCode::BAD_REQUEST, e),
    };
    let mut cursor = Cursor::new();
    let after = last_event_id(headers).or(param(query, "after"));
    if let Some(after) = after.filter(|a| sse::valid_id(a)) {
        cursor.insert("barre", after.to_string());
    }
    let source = Source {
        name: "barre",
        upstream: app.barre.clone(),
        request: Box::new(move |after| after_request("follow", after, vm.as_deref())),
    };
    sse::response(app, vec![source], cursor, |c| c["barre"].clone())
}
