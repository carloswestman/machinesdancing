//! The routes (docs/design/web-app.md, The API): reads, a token for the
//! writes, and the two writes, `answer` and `stop`, which are narrow.

use std::collections::BTreeSet;
use std::sync::Arc;

use hyper::body::Bytes;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, StatusCode, Uri};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::metrics::Range;
use crate::sse::{self, Cursor, Source};
use crate::upstream::{Error, Upstream};
use crate::{App, Resp, assets, error_response, json_response};

/// Lines of mime's record asked for at a time, and the most pages looked
/// through for a ticket's messages.
const PAGE: usize = 10_000;
const PAGES: usize = 50;
/// How far back a stream without a `Last-Event-ID` starts.
const HISTORY: std::time::Duration = std::time::Duration::from_secs(3600);
/// The most lines `recent` of barre answers.
const EGRESS_MAX: u64 = 5000;

pub async fn route(
    app: &Arc<App>,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    body: Result<Bytes, StatusCode>,
) -> Resp {
    if method == Method::POST {
        let segments: Vec<&str> = uri.path().trim_start_matches('/').split('/').collect();
        let mut r = match segments.as_slice() {
            ["api", "answer"] => write(app, headers, body, answer).await,
            ["api", "note"] => write(app, headers, body, note).await,
            ["api", "stop"] => write(app, headers, body, stop).await,
            ["api", "tickets"] => write(app, headers, body, write_ticket).await,
            ["api", "tickets", id, op @ ("queue" | "discard")] if valid_ticket(id) => {
                let id = id.to_string();
                let op = if *op == "queue" { "queue" } else { "discard" };
                write(app, headers, body, move |app, _: Nothing| {
                    change_draft(app, op, id)
                })
                .await
            }
            _ => error_response(StatusCode::NOT_FOUND, "no such route"),
        };
        r.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return r;
    }
    if method != Method::GET {
        let mut r = error_response(
            StatusCode::METHOD_NOT_ALLOWED,
            "only GET and POST are allowed",
        );
        r.headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET, POST"));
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
        ["tickets", id, "events"] if valid_ticket(id) => events(app, id).await,
        ["types"] => tool(app.regisseur.call(&json!({"op": "types"})), &app.regisseur).await,
        ["metrics"] => metrics(app, &query).await,
        ["history"] => history(app, &query).await,
        ["session"] => session(app),
        ["answer"] | ["note"] | ["stop"] | ["tickets", _, "queue" | "discard"] => {
            let mut r = error_response(StatusCode::METHOD_NOT_ALLOWED, "this is a POST");
            r.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("POST"));
            r
        }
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

/// A ticket's conversation, as found in mime's record.
struct Conversation {
    /// The `ROLE:VM` endpoints of the agents regisseur lists for it now.
    agents: BTreeSet<String>,
    messages: Vec<Value>,
    /// Whether the whole record was searched.
    complete: bool,
}

/// The ticket's conversation: the record's lines to or from its agents'
/// endpoints (`ROLE:VM`), and those that name the ticket in their refs. A VM that's gone is
/// no longer known to regisseur, so what is found by it is what its refs
/// say (design, open question 6).
async fn conversation(app: &App, id: &str) -> Result<Conversation, Box<Resp>> {
    let shown = app
        .regisseur
        .call(&json!({"op": "show", "ticket": id}))
        .await
        .map_err(|e| Box::new(tool_error(&app.regisseur, e)))?;
    // mime names an agent's endpoint `ROLE:VM`.
    let agents: BTreeSet<String> = shown["ticket"]["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| Some(format!("{}:{}", a["role"].as_str()?, a["vm"].as_str()?)))
        .collect();
    let mut endpoints = agents.clone();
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
        let reply = app
            .mime
            .call(&req)
            .await
            .map_err(|e| Box::new(tool_error(&app.mime, e)))?;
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
            // A review the lead proposed names the ticket by its URL.
            let reviews_it = m["type"] == "propose-review"
                && m["refs"].as_array().is_some_and(|r| {
                    r.iter()
                        .any(|r| r.as_str().is_some_and(|r| r.ends_with(&task_url)))
                });
            let related = reviews_it
                || m["refs"]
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
    Ok(Conversation {
        agents,
        messages: found,
        complete,
    })
}

async fn messages(app: &App, id: &str) -> Resp {
    match conversation(app, id).await {
        Ok(c) => json_response(
            StatusCode::OK,
            &json!({"ticket": id, "messages": c.messages, "complete": c.complete}),
        ),
        Err(r) => *r,
    }
}

/// `GET /api/tickets/:id/events`: the ticket's timeline, from what the app
/// holds (see metrics.rs); no record is read for it. regisseur is asked
/// whether it knows the ticket: a ticket without events (a new one) is `[]`.
async fn events(app: &App, id: &str) -> Resp {
    if let Err(e) = app
        .regisseur
        .call(&json!({"op": "show", "ticket": id}))
        .await
    {
        return tool_error(&app.regisseur, e);
    }
    let (loaded, held) = app.metrics.with(|s| (s.regisseur.loaded, s.timeline(id)));
    if !loaded {
        return json_response(
            StatusCode::SERVICE_UNAVAILABLE,
            &json!({"error": "the event record is still being read", "tool": "regisseur", "available": false}),
        );
    }
    let (events, cut) = held.unwrap_or_default();
    json_response(
        StatusCode::OK,
        &json!({"ticket": id, "events": events, "truncated": cut}),
    )
}

/// `GET /api/metrics?range=1d|7d|30d` (7d by default): the dashboard's numbers,
/// from what the app holds; no record is read for it.
async fn metrics(app: &App, query: &[(String, String)]) -> Resp {
    let range = match param(query, "range") {
        None => Some(Range::Week),
        Some(r) => Range::parse(r),
    };
    match range {
        Some(r) => json_response(StatusCode::OK, &app.metrics.report(app, r).await),
        None => error_response(StatusCode::BAD_REQUEST, "range is 1d, 7d or 30d"),
    }
}

/// `GET /api/session`: a token for the writes of this page.
fn session(app: &App) -> Resp {
    json_response(
        StatusCode::OK,
        &json!({"token": app.sessions.issue(), "expires_in": app.sessions.ttl().as_secs()}),
    )
}

const TOKEN_HEADER: &str = "x-csrf-token";

/// What a write passes after the Host and Origin check: a valid token in
/// a header, a JSON body of no more than the limit, and no unknown field.
async fn write<'a, T, F, Fut>(
    app: &'a Arc<App>,
    headers: &HeaderMap,
    body: Result<Bytes, StatusCode>,
    run: F,
) -> Resp
where
    T: for<'de> Deserialize<'de>,
    F: FnOnce(&'a App, T) -> Fut,
    Fut: Future<Output = Resp>,
{
    let mut tokens = headers.get_all(TOKEN_HEADER).iter();
    let token = match (tokens.next(), tokens.next()) {
        (Some(t), None) => t.to_str().ok(),
        _ => None,
    };
    match token {
        None => {
            return error_response(
                StatusCode::FORBIDDEN,
                "a write needs a session token in the X-CSRF-Token header (GET /api/session)",
            );
        }
        Some(t) if !app.sessions.valid(t) => {
            return error_response(
                StatusCode::FORBIDDEN,
                "the session token isn't valid: it expired, or the app restarted; reload the page",
            );
        }
        Some(_) => {}
    }
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
        });
    if !is_json {
        return error_response(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "the body is JSON, with Content-Type: application/json",
        );
    }
    let body = match body {
        Ok(b) => b,
        Err(status) => return error_response(status, "the body is too large or unreadable"),
    };
    match serde_json::from_slice::<T>(&body) {
        Ok(v) => run(app, v).await,
        Err(e) => error_response(
            StatusCode::BAD_REQUEST,
            &format!("the body isn't right: {e}"),
        ),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteBody {
    ticket: String,
    text: String,
    /// Which agent, when the ticket has several.
    to: Option<String>,
}

/// What mime accepts of a note's text, in characters.
const NOTE_MAX: usize = 16_384;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerBody {
    ticket: String,
    /// The id of the question's message in mime's record.
    question: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StopBody {
    ticket: String,
}

/// The body of a write that says nothing more than its path does: `{}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

/// A ticket as the form writes it; regisseur checks it against `ticket.json`
/// and against the instance, and says why when it refuses.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketBody {
    id: String,
    title: String,
    text: String,
    repo: Option<String>,
    role: Option<String>,
    state: String,
}

/// regisseur's refusal of a write, as it said it.
fn refusal(m: String, status: StatusCode) -> Resp {
    json_response(
        status,
        &json!({"error": m, "tool": "regisseur", "available": true}),
    )
}

/// `POST /api/tickets`: regisseur's `write`, a new draft or queued ticket, or
/// the edit of a draft. The state is checked there; what it says of a used
/// id, an unknown role or a state it won't write is what the page shows.
async fn write_ticket(app: &App, b: TicketBody) -> Resp {
    if !valid_ticket(&b.id) {
        return error_response(StatusCode::BAD_REQUEST, "id isn't a ticket id");
    }
    let mut req = json!({
        "op": "write", "id": b.id, "title": b.title, "text": b.text, "state": b.state,
    });
    if let Some(r) = &b.repo {
        req["repo"] = json!(r);
    }
    if let Some(r) = &b.role {
        req["role"] = json!(r);
    }
    match app.regisseur.call(&req).await {
        Ok(_) => json_response(StatusCode::OK, &json!({"ticket": b.id, "state": b.state})),
        Err(Error::Refused(m)) => refusal(m, StatusCode::UNPROCESSABLE_ENTITY),
        Err(e) => tool_error(&app.regisseur, e),
    }
}

/// `POST /api/tickets/:id/queue` and `/discard`: a draft becomes queued, or is deleted.
async fn change_draft(app: &App, op: &'static str, id: String) -> Resp {
    match app.regisseur.call(&json!({"op": op, "ticket": id})).await {
        Ok(_) => {
            let state = if op == "queue" { "queued" } else { "discarded" };
            json_response(StatusCode::OK, &json!({"ticket": id, "state": state}))
        }
        Err(Error::Refused(m)) if m.starts_with("no ticket") => {
            error_response(StatusCode::NOT_FOUND, &m)
        }
        Err(Error::Refused(m)) => refusal(m, StatusCode::CONFLICT),
        Err(e) => tool_error(&app.regisseur, e),
    }
}

fn accepted(m: &Value) -> bool {
    m["outcome"].as_str().is_none_or(|o| o == "accepted")
}

/// `POST /api/answer`: the question must be in mime's record, a `question`
/// from one of the ticket's agents to the human, accepted, with no answer
/// of the human's to it (by `refs`, or, with none, since). Then mime's `answer`, with the
/// question in its refs; mime checks the channel and the schema again.
async fn answer(app: &App, b: AnswerBody) -> Resp {
    if !valid_ticket(&b.ticket) {
        return error_response(StatusCode::BAD_REQUEST, "ticket isn't a ticket id");
    }
    if !sse::valid_id(&b.question) {
        return error_response(StatusCode::BAD_REQUEST, "question isn't a message id");
    }
    if b.text.trim().is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "the answer has no text");
    }
    let conv = match conversation(app, &b.ticket).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let Some(q) = conv
        .messages
        .iter()
        .find(|m| m["id"] == b.question.as_str())
    else {
        return error_response(
            StatusCode::CONFLICT,
            "that message isn't in the record of this ticket",
        );
    };
    let agent = q["from"].as_str().unwrap_or_default();
    if q["type"] != "question" || q["to"] != "human" || !accepted(q) {
        return error_response(
            StatusCode::CONFLICT,
            "that message isn't a question to the human",
        );
    }
    if !conv.agents.contains(agent) {
        return error_response(
            StatusCode::CONFLICT,
            "that question isn't from an agent that this ticket has now",
        );
    }
    // An answer answers the question its refs name; one with no refs (from a
    // shell) answers the agent's earlier questions.
    let answered = conv.messages.iter().any(|m| {
        let refs = m["refs"].as_array().map_or(&[][..], |r| r.as_slice());
        m["type"] == "answer"
            && m["from"] == "human"
            && m["to"] == agent
            && accepted(m)
            && if refs.is_empty() {
                m["id"].as_str().unwrap_or_default() > b.question.as_str()
            } else {
                refs.iter().any(|r| r == b.question.as_str())
            }
    });
    if answered {
        return error_response(StatusCode::CONFLICT, "that question has an answer already");
    }
    let sent = app
        .mime
        .call(&json!({
            "op": "send", "type": "answer", "to": agent,
            "refs": [b.question], "body": {"text": b.text},
        }))
        .await;
    match sent {
        Ok(v) => json_response(StatusCode::OK, &json!({"id": v["id"]})),
        // mime's own refusal, as it said it.
        Err(Error::Refused(m)) => json_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!({"error": m, "tool": "mime", "available": true}),
        ),
        Err(e) => tool_error(&app.mime, e),
    }
}

/// `POST /api/note`: mime's `note` as the human to the ticket's agent, with
/// the ticket's file URL (the one regisseur's `task` carries) in `refs`, so the
/// note and the agent's reply are in the ticket's conversation.
async fn note(app: &App, b: NoteBody) -> Resp {
    if !valid_ticket(&b.ticket) {
        return error_response(StatusCode::BAD_REQUEST, "ticket isn't a ticket id");
    }
    if b.text.trim().is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "the note has no text");
    }
    if b.text.chars().count() > NOTE_MAX {
        return error_response(
            StatusCode::BAD_REQUEST,
            "the note is over 16 KiB (16384 characters)",
        );
    }
    let conv = match conversation(app, &b.ticket).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let agent = match (conv.agents.len(), &b.to) {
        (0, _) => {
            return error_response(StatusCode::CONFLICT, "this ticket has no agent now");
        }
        (1, None) => conv.agents.iter().next().cloned().unwrap_or_default(),
        (_, None) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "this ticket has several agents: `to` says which",
            );
        }
        (_, Some(to)) if conv.agents.contains(to) => to.clone(),
        (_, Some(_)) => {
            return error_response(
                StatusCode::CONFLICT,
                "`to` isn't an agent that this ticket has now",
            );
        }
    };
    let task_url = format!("/tickets/{}.md", b.ticket);
    let url = conv
        .messages
        .iter()
        .rev()
        .filter(|m| m["from"] == "system" && m["type"] == "task")
        .flat_map(|m| m["refs"].as_array().into_iter().flatten())
        .filter_map(|r| r.as_str())
        .find(|r| r.ends_with(&task_url));
    let mut req = json!({
        "op": "send", "type": "note", "to": agent, "body": {"text": b.text},
    });
    if let Some(u) = url {
        req["refs"] = json!([u]);
    }
    match app.mime.call(&req).await {
        Ok(v) => json_response(StatusCode::OK, &json!({"id": v["id"]})),
        Err(Error::Refused(m)) => json_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!({"error": m, "tool": "mime", "available": true}),
        ),
        Err(e) => tool_error(&app.mime, e),
    }
}

/// `POST /api/stop`: regisseur's `stop`, which makes the ticket `cancelled`.
async fn stop(app: &App, b: StopBody) -> Resp {
    if !valid_ticket(&b.ticket) {
        return error_response(StatusCode::BAD_REQUEST, "ticket isn't a ticket id");
    }
    match app
        .regisseur
        .call(&json!({"op": "stop", "ticket": b.ticket}))
        .await
    {
        Ok(_) => json_response(
            StatusCode::OK,
            &json!({"ticket": b.ticket, "state": "cancelled"}),
        ),
        Err(Error::Refused(m)) if m.starts_with("no ticket") => {
            error_response(StatusCode::NOT_FOUND, &m)
        }
        Err(Error::Refused(m)) => json_response(
            StatusCode::CONFLICT,
            &json!({"error": m, "tool": "regisseur", "available": true}),
        ),
        Err(e) => tool_error(&app.regisseur, e),
    }
}

fn last_event_id(headers: &HeaderMap) -> Option<&str> {
    headers.get("last-event-id")?.to_str().ok()
}

/// regisseur's events, mime's records and barre's lines, merged: the one
/// stream a tab follows. The id of an event is the cursor after it:
/// `r=<regisseur id>;m=<mime id>;b=<barre id>` (a part is empty until its
/// source has sent a line).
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
            Some(("b", id)) if sse::valid_id(id) => {
                cursor.insert("barre", id.to_string());
            }
            _ => {}
        }
    }
    // Without a cursor, all three start from the last hour, so a reload
    // shows the recent past. (Without `after`, regisseur's and barre's
    // follow start from now and mime's from the record's start.)
    if last_event_id(headers).is_none() {
        cursor.insert("regisseur", sse::ulid_ago(HISTORY));
        cursor.insert("mime", sse::ulid_ago(HISTORY));
        cursor.insert("barre", sse::ulid_ago(HISTORY));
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
        Source {
            name: "barre",
            upstream: app.barre.clone(),
            request: Box::new(|after| after_request("follow", after, None)),
        },
    ];
    sse::response(app, sources, cursor, |c| {
        let part =
            |k: &str, name: &str| c.get(name).map_or(String::new(), |id| format!("{k}={id}"));
        format!(
            "{};{};{}",
            part("r", "regisseur"),
            part("m", "mime"),
            part("b", "barre")
        )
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
    if param(query, "since").is_some() || param(query, "until").is_some() {
        return egress_counts(app, vm, query).await;
    }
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

/// The most lines of barre's record read to count a window.
const COUNT_ROOM: usize = 400_000;
/// Lines asked of barre's `log` per page when counting: its most.
const COUNT_PAGE: usize = 10_000;

/// `GET /api/egress?since=MS&until=MS&bucket=MS[&vm=]`: the window counted by endpoint
/// and bucket (see `egress.rs`), from barre's record, with the day before it read too,
/// so a new endpoint can be told. `through` is the id of the last line counted.
async fn egress_counts(app: &App, vm: Option<String>, query: &[(String, String)]) -> Resp {
    let num = |k: &str| {
        param(query, k)
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|v| *v >= 0)
    };
    let (Some(since), Some(until), Some(bucket)) = (num("since"), num("until"), num("bucket"))
    else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "since, until and bucket are milliseconds",
        );
    };
    let day = crate::metrics::DAY_MS;
    if bucket < 1000
        || until <= since
        || until - since > 8 * day
        || (until - since + bucket - 1) / bucket > crate::egress::MAX_BUCKETS
    {
        return error_response(
            StatusCode::BAD_REQUEST,
            "the window is at most 8 days, in at most 200 buckets of a second or more",
        );
    }
    let filter = vm.map_or(json!({}), |vm| json!({"vm": vm}));
    let lines = match day_of_record(
        &app.barre,
        "log",
        "lines",
        filter,
        ((since - day).max(0), until),
        COUNT_ROOM,
        COUNT_PAGE,
    )
    .await
    {
        Ok(l) => l,
        Err(e) => return tool_error(&app.barre, e),
    };
    let through = lines
        .0
        .last()
        .and_then(|l| l["id"].as_str())
        .map(String::from);
    let mut out = crate::egress::count(&lines.0, since, until, bucket);
    out["truncated"] = json!(lines.1);
    out["through"] = json!(through);
    json_response(StatusCode::OK, &out)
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

/// The most lines `GET /api/history` returns for a day, regisseur's and mime's together.
pub const HISTORY_CAP: usize = 50_000;
/// Lines asked for per page of a day.
const DAY_PAGE: usize = 1000;

/// One UTC day as `[start, end)` in ms, for `YYYY-MM-DD` naming a real date.
fn day_bounds(day: &str) -> Option<(i64, i64)> {
    let b = day.as_bytes();
    if b.len() != 10
        || !b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
    {
        return None;
    }
    let start = crate::metrics::parse_time(&format!("{day}T00:00:00Z"))?;
    (crate::metrics::day_of(start) == day).then_some((start, start + crate::metrics::DAY_MS))
}

/// One tool's lines of the day, in the tool's order, in pages from the
/// day's start id, until a page is short, a line is past the day, or `room`
/// lines are held. Says whether it stopped for room. `filter`'s fields go in
/// each request (barre's `refused`).
async fn day_of_record(
    up: &Upstream,
    op: &str,
    key: &str,
    filter: Value,
    (start, end): (i64, i64),
    room: usize,
    page: usize,
) -> Result<(Vec<Value>, bool), Error> {
    let mut out = Vec::new();
    let mut after = sse::ulid_for((start - 1).max(0) as u64);
    loop {
        let mut req = json!({"op": op, "limit": page, "after": after});
        if let (Some(r), Some(f)) = (req.as_object_mut(), filter.as_object()) {
            r.extend(f.clone());
        }
        let reply = up.call(&req).await?;
        let lines = reply[key].as_array().map_or(&[][..], |l| l.as_slice());
        for l in lines {
            let ms = match l["id"].as_str().and_then(sse::ulid_ms) {
                Some(ms) => ms as i64,
                None => at_ms(l),
            };
            if ms >= end {
                return Ok((out, false));
            }
            // `after` is the id just before the day, and an id in the millisecond
            // before it still sorts after: not the day's.
            if ms < start {
                continue;
            }
            if out.len() >= room {
                return Ok((out, true));
            }
            out.push(l.clone());
        }
        match lines.last().and_then(|l| l["id"].as_str()) {
            Some(last) if lines.len() >= page => after = last.to_string(),
            _ => return Ok((out, false)),
        }
    }
}

pub(crate) fn at_ms(l: &Value) -> i64 {
    l["at"]
        .as_str()
        .and_then(crate::metrics::parse_time)
        .unwrap_or(0)
}

/// `GET /api/history?day=YYYY-MM-DD`: that UTC day of regisseur's events and
/// mime's lines, as `/api/stream` sends them (`{source, id, event}`), merged
/// by time (regisseur's first at a tie), at most [`HISTORY_CAP`] of them
/// (`truncated` says if there were more); and barre's refusals of the day,
/// from its record. Read in pages, as the metrics are.
async fn history(app: &App, query: &[(String, String)]) -> Resp {
    let Some(bounds) = param(query, "day").and_then(day_bounds) else {
        return error_response(StatusCode::BAD_REQUEST, "day is a date, YYYY-MM-DD");
    };
    let day = param(query, "day").unwrap_or_default();
    let reg = day_of_record(
        &app.regisseur,
        "events",
        "events",
        json!({}),
        bounds,
        HISTORY_CAP,
        DAY_PAGE,
    )
    .await;
    let (reg, reg_cut) = match reg {
        Ok(r) => r,
        Err(e) => return tool_error(&app.regisseur, e),
    };
    let mim = day_of_record(
        &app.mime,
        "log",
        "lines",
        json!({}),
        bounds,
        HISTORY_CAP - reg.len(),
        DAY_PAGE,
    )
    .await;
    let (mim, mim_cut) = match mim {
        Ok(r) => r,
        Err(e) => return tool_error(&app.mime, e),
    };
    let item = |source: &str, l: Value| json!({"source": source, "id": l["id"], "event": l});
    let mut lines = Vec::with_capacity(reg.len() + mim.len());
    let (mut a, mut b) = (reg.into_iter().peekable(), mim.into_iter().peekable());
    loop {
        let take_reg = match (a.peek(), b.peek()) {
            (Some(x), Some(y)) => at_ms(x) <= at_ms(y),
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        lines.push(if take_reg {
            item("regisseur", a.next().unwrap_or_default())
        } else {
            item("mime", b.next().unwrap_or_default())
        });
    }
    let barre = day_of_record(
        &app.barre,
        "log",
        "lines",
        json!({"refused": true}),
        bounds,
        HISTORY_CAP,
        DAY_PAGE,
    )
    .await;
    let barre = match barre {
        Ok((refused, cut)) => json!({
            "available": true, "truncated": cut,
            "lines": refused.into_iter().map(|l| item("barre", l)).collect::<Vec<_>>(),
        }),
        Err(e) => json!({"available": false, "error": format!("{e:?}"), "lines": []}),
    };
    json_response(
        StatusCode::OK,
        &json!({
            "day": day, "cap": HISTORY_CAP, "count": lines.len(),
            "truncated": reg_cut || mim_cut, "lines": lines, "barre": barre,
        }),
    )
}
