//! The routes (docs/design/web-app.md, The API): reads, a token for the
//! writes, and the two writes, `answer` and `stop`, which are narrow.

use std::collections::BTreeSet;
use std::sync::Arc;

use hyper::body::Bytes;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, StatusCode, Uri};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::barres::BarreHost;
use crate::metrics::Range;
use crate::sse::{self, Cursor, Source};
use crate::upstream::{Error, Upstream};
use crate::{App, Instance, Resp, assets, error_response, json_response};

/// Lines of mime's record asked for at a time, and the most pages looked
/// through for a ticket's messages.
const PAGE: usize = 10_000;
const PAGES: usize = 50;
/// How far back a stream without a `Last-Event-ID` starts.
const HISTORY: std::time::Duration = std::time::Duration::from_secs(3600);
/// The most lines `recent` of barre answers.
const EGRESS_MAX: u64 = 5000;

/// What every instance route answers when the path has no instance and the
/// host has several.
const SEVERAL: &str = "this host has several instances: use /api/i/<name>/ before the route";

pub async fn route(
    app: &Arc<App>,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    body: Result<Bytes, StatusCode>,
) -> Resp {
    if method != Method::GET && method != Method::POST {
        let mut r = error_response(
            StatusCode::METHOD_NOT_ALLOWED,
            "only GET and POST are allowed",
        );
        r.headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET, POST"));
        return r;
    }
    let path = uri.path();
    if method == Method::GET && !path.starts_with("/api/") {
        return assets::serve(app, path);
    }
    let query = query(uri);
    // Each segment percent-decoded: the page encodes what it puts in a path
    // (a room's name, `ticket:fix-login`, comes as `ticket%3Afix-login`).
    // Split first, so an encoded `/` stays inside its segment.
    let decoded: Vec<String> = path
        .strip_prefix("/api/")
        .unwrap_or_default()
        .split('/')
        .map(percent_decode)
        .collect();
    let segments: Vec<&str> = decoded.iter().map(String::as_str).collect();
    let mut r = match segments.as_slice() {
        ["session"] if method == Method::GET => session(app),
        ["instances"] if method == Method::GET => json_response(
            StatusCode::OK,
            &json!({"instances": app.instances.iter().map(|i| &i.name).collect::<Vec<_>>()}),
        ),
        // The instance is the one in the path, and only that: no route takes it
        // from the body or a header.
        ["i", name, rest @ ..] => match app.instance(name) {
            Some(inst) => instance_route(app, inst, method, rest, &query, headers, body).await,
            // It lists none of the names: an unknown name is told nothing.
            None => error_response(StatusCode::NOT_FOUND, "no such instance"),
        },
        // The routes from before instances: a tab open across the deploy.
        rest => match app.instances.as_slice() {
            [inst] => instance_route(app, inst, method, rest, &query, headers, body).await,
            _ if is_instance_route(rest) => error_response(StatusCode::BAD_REQUEST, SEVERAL),
            _ => error_response(StatusCode::NOT_FOUND, "no such route"),
        },
    };
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// Whether `segments` (after `/api/`) are a route that belongs to an instance.
fn is_instance_route(segments: &[&str]) -> bool {
    match segments {
        ["tickets"]
        | ["types"]
        | ["instance"]
        | ["schedules"]
        | ["metrics"]
        | ["history"]
        | ["stream"]
        | ["egress"]
        | ["egress", "stream"]
        | ["rooms"]
        | ["answer"]
        | ["note"]
        | ["stop"] => true,
        ["rooms", name, "messages"] => valid_room(name),
        ["schedules", name, "pause" | "resume" | "delete"] => valid_schedule(name),
        ["tickets", id]
        | [
            "tickets",
            id,
            "messages" | "events" | "queue" | "discard" | "follow" | "unfollow" | "post-review"
            | "dismiss",
        ] => valid_ticket(id),
        _ => false,
    }
}

/// A route of one instance, `segments` being what follows its name.
async fn instance_route(
    app: &Arc<App>,
    inst: &Instance,
    method: &Method,
    segments: &[&str],
    query: &[(String, String)],
    headers: &HeaderMap,
    body: Result<Bytes, StatusCode>,
) -> Resp {
    if method == Method::POST {
        return match segments {
            ["answer"] => write(app, inst, headers, body, answer).await,
            ["note"] => write(app, inst, headers, body, note).await,
            ["stop"] => write(app, inst, headers, body, stop).await,
            ["tickets"] => write(app, inst, headers, body, write_ticket).await,
            ["schedules"] => write(app, inst, headers, body, write_schedule).await,
            ["schedules", name, op @ ("pause" | "resume" | "delete")] if valid_schedule(name) => {
                let name = name.to_string();
                let op = match *op {
                    "pause" => "pause-schedule",
                    "resume" => "resume-schedule",
                    _ => "delete-schedule",
                };
                write(app, inst, headers, body, move |inst, _: Nothing| {
                    change_schedule(inst, op, name)
                })
                .await
            }
            ["rooms", name, "messages"] => {
                if !valid_room(name) {
                    return error_response(StatusCode::BAD_REQUEST, ROOM_NAME);
                }
                let name = name.to_string();
                write(app, inst, headers, body, move |inst, b: RoomPost| {
                    room_post(inst, name, b)
                })
                .await
            }
            ["tickets", id, op @ ("queue" | "discard")] if valid_ticket(id) => {
                let id = id.to_string();
                let op = if *op == "queue" { "queue" } else { "discard" };
                write(app, inst, headers, body, move |inst, _: Nothing| {
                    change_draft(inst, op, id)
                })
                .await
            }
            ["tickets", id, op @ ("follow" | "unfollow")] if valid_ticket(id) => {
                let id = id.to_string();
                let op = if *op == "follow" {
                    "add-follower"
                } else {
                    "remove-follower"
                };
                write(app, inst, headers, body, move |inst, b: LeadBody| {
                    follow(inst, op, id, b)
                })
                .await
            }
            ["tickets", id, "post-review"] if valid_ticket(id) => {
                let id = id.to_string();
                write(app, inst, headers, body, move |inst, b: PostReviewBody| {
                    post_review(inst, id, b)
                })
                .await
            }
            ["tickets", id, "dismiss"] if valid_ticket(id) => {
                let id = id.to_string();
                write(app, inst, headers, body, move |inst, b: DismissBody| {
                    dismiss(inst, id, b)
                })
                .await
            }
            _ => error_response(StatusCode::NOT_FOUND, "no such route"),
        };
    }
    match segments {
        ["tickets"] => tickets(app, inst, query).await,
        ["rooms"] => rooms(inst).await,
        ["rooms", name, "messages"] if valid_room(name) => room_messages(inst, name).await,
        ["rooms", _, "messages"] => error_response(StatusCode::BAD_REQUEST, ROOM_NAME),
        ["tickets", id] if valid_ticket(id) => ticket(inst, id).await,
        ["tickets", id, "messages"] if valid_ticket(id) => messages(inst, id).await,
        ["tickets", id, "events"] if valid_ticket(id) => events(inst, id).await,
        ["types"] => {
            tool(
                inst.regisseur.call(&json!({"op": "types"})),
                &inst.regisseur,
            )
            .await
        }
        ["instance"] => {
            tool(
                inst.regisseur.call(&json!({"op": "instance"})),
                &inst.regisseur,
            )
            .await
        }
        ["schedules"] => {
            tool(
                inst.regisseur.call(&json!({"op": "schedules"})),
                &inst.regisseur,
            )
            .await
        }
        ["metrics"] => metrics(app, inst, query).await,
        ["history"] => history(app, inst, query).await,
        ["answer"]
        | ["note"]
        | ["stop"]
        | ["schedules", _, "pause" | "resume" | "delete"]
        | [
            "tickets",
            _,
            "queue" | "discard" | "follow" | "unfollow" | "post-review" | "dismiss",
        ] => {
            let mut r = error_response(StatusCode::METHOD_NOT_ALLOWED, "this is a POST");
            r.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("POST"));
            r
        }
        ["stream"] => stream(app, inst, headers),
        ["egress"] => egress(app, inst, query).await,
        ["egress", "stream"] => egress_stream(app, inst, query, headers).await,
        _ => error_response(StatusCode::NOT_FOUND, "no such route"),
    }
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

/// A schedule's name is a file name in the work repo too.
fn valid_schedule(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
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
async fn tickets(app: &App, inst: &Instance, query: &[(String, String)]) -> Resp {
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
    match inst
        .regisseur
        .call(&json!({"op": "ls", "finished": finished}))
        .await
    {
        Ok(v) => {
            let mut v = strip_ok(v);
            if app.barres.many() {
                with_barre_hosts(app, &mut v);
            }
            json_response(StatusCode::OK, &v)
        }
        Err(e) => tool_error(&inst.regisseur, e),
    }
}

/// regisseur's list, with each host's barre in `slots.hosts`: `barre` is
/// `{reachable, since, error}`, which the Dashboard's Agents card says a line
/// per host with. A host's lines stop when it can't be reached; this is the
/// one place that says so.
fn with_barre_hosts(app: &App, ls: &mut Value) {
    let states = app.barres.states();
    if let Some(hosts) = ls["slots"]["hosts"].as_array_mut() {
        for h in hosts {
            if let Some(st) = states.iter().find(|s| s["name"] == h["name"]) {
                h["barre"] = json!({
                    "reachable": st["reachable"], "since": st["since"], "error": st["error"],
                });
            }
        }
    }
}

async fn ticket(inst: &Instance, id: &str) -> Resp {
    tool(
        inst.regisseur.call(&json!({"op": "show", "ticket": id})),
        &inst.regisseur,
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
    /// The URL of the ticket's file in the instance's work repo, as regisseur's
    /// `task` carries it, if regisseur says which repo that is.
    task_url: Option<String>,
}

/// The ticket's conversation: the record's lines to or from its agents'
/// endpoints (`ROLE:VM`), and those that name the ticket in their refs. A VM that's gone is
/// no longer known to regisseur, so what is found by it is what its refs
/// say (design, open question 6).
async fn conversation(inst: &Instance, id: &str) -> Result<Conversation, Box<Resp>> {
    let shown = inst
        .regisseur
        .call(&json!({"op": "show", "ticket": id}))
        .await
        .map_err(|e| Box::new(tool_error(&inst.regisseur, e)))?;
    // mime names an agent's endpoint `ROLE:VM`.
    let agents: BTreeSet<String> = shown["ticket"]["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| Some(format!("{}:{}", a["role"].as_str()?, a["vm"].as_str()?)))
        .collect();
    let mut endpoints = agents.clone();
    // A finished ticket lists no agents: its task in the record names them.
    // The URL is matched whole: two work repos can both have a `tickets/<id>.md`.
    let task_url = shown["work"]
        .as_str()
        .map(|w| format!("{}/blob/HEAD/tickets/{id}.md", w.trim_end_matches('/')));
    let is_task_url = |r: &Value| match (&task_url, r.as_str()) {
        (Some(url), Some(r)) => r == url,
        _ => false,
    };
    let mut found = Vec::new();
    let mut after: Option<String> = None;
    let mut complete = false;
    for _ in 0..PAGES {
        let mut req = json!({"op": "log", "limit": PAGE});
        if let Some(a) = &after {
            req["after"] = json!(a);
        }
        let reply = inst
            .mime
            .call(&req)
            .await
            .map_err(|e| Box::new(tool_error(&inst.mime, e)))?;
        let lines = reply["lines"].as_array().map_or(&[][..], |l| l.as_slice());
        for m in lines {
            if m["from"] == "system"
                && m["type"] == "task"
                && m["refs"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(is_task_url))
                && let Some(to) = m["to"].as_str()
            {
                endpoints.insert(to.to_string());
            }
            // A review the lead proposed names the ticket by its URL.
            let reviews_it = m["type"] == "propose-review"
                && m["refs"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(is_task_url));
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
        task_url,
    })
}

async fn messages(inst: &Instance, id: &str) -> Resp {
    match conversation(inst, id).await {
        Ok(c) => json_response(
            StatusCode::OK,
            &json!({"ticket": id, "messages": c.messages, "complete": c.complete}),
        ),
        Err(r) => *r,
    }
}

const ROOM_NAME: &str =
    "that isn't a room's name: lowercase letters, digits and - : _ . (at most 64)";

/// A room's name, as mime accepts one (`ticket:fix-login`).
fn valid_room(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.chars().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | ':' | '_' | '.')
        })
        && !name.contains("..")
}

/// The record's lines that `keep` picks, oldest first, and whether the whole record was searched.
async fn record_where(
    inst: &Instance,
    keep: impl Fn(&Value) -> bool,
) -> Result<(Vec<Value>, bool), Box<Resp>> {
    let mut found = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..PAGES {
        let mut req = json!({"op": "log", "limit": PAGE});
        if let Some(a) = &after {
            req["after"] = json!(a);
        }
        let reply = inst
            .mime
            .call(&req)
            .await
            .map_err(|e| Box::new(tool_error(&inst.mime, e)))?;
        let lines = reply["lines"].as_array().map_or(&[][..], |l| l.as_slice());
        found.extend(lines.iter().filter(|m| keep(m)).cloned());
        match lines.last().and_then(|l| l["id"].as_str()) {
            Some(last) if lines.len() >= PAGE => after = Some(last.to_string()),
            _ => return Ok((found, true)),
        }
    }
    Ok((found, false))
}

/// What a room waits on the human for: its oldest ask (a question from a member, or a
/// proposal such as `propose-review`) that no later post of the human's answers. An answer
/// closes the asks its `re` or refs name; one that names none, the earlier asks. A proposed
/// review also stops waiting when the human posts a note after it, and when `stands` says it
/// no longer does (see `review_stands`). Posts are oldest first.
pub fn room_waits(posts: &[Value], stands: impl Fn(&Value) -> bool) -> Option<Value> {
    open_asks(posts).into_iter().find(|q| stands(q)).map(|q| {
        let mut w = json!({"message": q["id"], "type": q["type"], "from": q["from"]});
        if q["type"] == "propose-review" && q["pull_request"].is_string() {
            w["pull_request"] = q["pull_request"].clone();
        }
        w
    })
}

/// Whether a proposed review (an ask of a room, its `pull_request` naming the PR) is still
/// worth the human's answer: the ticket whose pull request that is is still in `review`
/// (`tickets` is regisseur's list; None when it isn't known, which leaves the ticket's state
/// out), and no ready-for-review for that PR came after the proposal (`ready` is the id of the
/// latest one recorded), and it hasn't been posted (`posted`: regisseur recorded a `review.posted`
/// for it). `posted` also says a proposal of any kind was dismissed (`ask.dismissed`): it stops
/// waiting. Other asks stand.
pub fn review_stands(
    ask: &Value,
    tickets: Option<&[Value]>,
    ready: Option<&str>,
    posted: bool,
) -> bool {
    // Posted (a review) or dismissed (any proposal): the human has acted on it.
    if posted {
        return false;
    }
    if ask["type"] != "propose-review" {
        return true;
    }
    let Some(pr) = ask["pull_request"].as_str() else {
        return true;
    };
    if ready.is_some_and(|r| r > ask["id"].as_str().unwrap_or_default()) {
        return false;
    }
    tickets.is_none_or(|ts| {
        ts.iter()
            .any(|t| t["pull_request"] == pr && t["state"] == "review")
    })
}

/// The asks of `posts` (oldest first) that no later answer of the human's closes.
pub fn open_asks(posts: &[Value]) -> Vec<&Value> {
    let mut open: Vec<&Value> = Vec::new();
    for m in posts.iter().filter(|m| accepted(m)) {
        let ty = m["type"].as_str().unwrap_or_default();
        if m["from"] == "human" {
            if ty == "note" {
                // Anything the human says in the room answers the reviews proposed before it.
                let id = m["id"].as_str().unwrap_or_default();
                open.retain(|q| {
                    q["type"] != "propose-review" || q["id"].as_str().unwrap_or_default() >= id
                });
                continue;
            }
            if ty != "answer" {
                continue;
            }
            let mut named: Vec<&str> = m["refs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            named.extend(m["re"].as_str());
            let id = m["id"].as_str().unwrap_or_default();
            open.retain(|q| {
                let qid = q["id"].as_str().unwrap_or_default();
                if named.is_empty() {
                    qid >= id
                } else {
                    !named.contains(&qid)
                }
            });
        } else if ty == "question" || ty.starts_with("propose-") {
            open.push(m);
        }
    }
    open
}

/// `GET /api/rooms`: mime's rooms, each with what the page needs of it: the human's rights, when
/// it last moved, and what it waits on the human for. The last two come from what the app holds
/// of the record (built on start, kept current from `follow`), so no request pages the record;
/// `complete` is false until the first read of it has finished.
async fn rooms(inst: &Instance) -> Resp {
    let listed = match inst.mime.call(&json!({"op": "rooms"})).await {
        Ok(v) => v,
        Err(e) => return tool_error(&inst.mime, e),
    };
    // The tickets as regisseur lists them, for the reviews that wait on one; unknown if it can't say.
    let tickets: Option<Vec<Value>> = inst
        .regisseur
        .call(&json!({"op": "ls", "finished": FINISHED_MAX}))
        .await
        .ok()
        .and_then(|v| v["tickets"].as_array().cloned());
    let (out, complete) = inst.metrics.with(|st| {
        let out: Vec<Value> = listed["rooms"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| {
                let name = r["name"].as_str().unwrap_or_default();
                let (last, waits) = st.room_summary(name, tickets.as_deref());
                let closed = r["closed"].as_bool().unwrap_or(false);
                json!({
                    "name": name,
                    "members": r["members"],
                    "human": r["members"]["human"],
                    "closed": closed,
                    "last": last,
                    "waiting": if closed { None } else { waits },
                })
            })
            .collect();
        (out, st.mime.loaded)
    });
    json_response(StatusCode::OK, &json!({"rooms": out, "complete": complete}))
}

/// `GET /api/rooms/:name/messages`: the room's posts, oldest first.
async fn room_messages(inst: &Instance, name: &str) -> Resp {
    let to = format!("room:{name}");
    match record_where(inst, |m| m["to"] == to.as_str()).await {
        Ok((posts, complete)) => json_response(
            StatusCode::OK,
            &json!({"room": name, "messages": posts, "complete": complete}),
        ),
        Err(r) => *r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoomPost {
    #[serde(rename = "type")]
    type_: String,
    text: String,
    re: Option<String>,
    refs: Option<Vec<String>>,
}

/// `POST /api/rooms/:name/messages`: a post to the room through the viewer socket, always as the
/// human. mime checks the room, the human's rights and the body; its refusal is the 422.
async fn room_post(inst: &Instance, name: String, b: RoomPost) -> Resp {
    if b.text.trim().is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "the post has no text");
    }
    if b.text.chars().count() > NOTE_MAX {
        return error_response(
            StatusCode::BAD_REQUEST,
            "the post is over 16 KiB (16384 characters)",
        );
    }
    if !valid_type(&b.type_) {
        return error_response(StatusCode::BAD_REQUEST, "type isn't a message type's name");
    }
    if b.re.as_deref().is_some_and(|r| !sse::valid_id(r)) {
        return error_response(StatusCode::BAD_REQUEST, "re isn't a message id");
    }
    let refs = b.refs.unwrap_or_default();
    if refs.len() > 16 || refs.iter().any(|r| r.is_empty() || r.len() > 2048) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "refs are at most 16, each a string",
        );
    }
    let mut req = json!({
        "op": "send", "type": b.type_, "to": format!("room:{name}"),
        "body": {"text": b.text},
    });
    if !refs.is_empty() {
        req["refs"] = json!(refs);
    }
    if let Some(re) = &b.re {
        req["re"] = json!(re);
    }
    match inst.mime.call(&req).await {
        Ok(v) => json_response(StatusCode::OK, &json!({"id": v["id"]})),
        Err(Error::Refused(m)) => json_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!({"error": m, "tool": "mime", "available": true}),
        ),
        Err(e) => tool_error(&inst.mime, e),
    }
}

fn valid_type(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 64
        && t.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// `GET /api/tickets/:id/events`: the ticket's timeline, from what the app
/// holds (see metrics.rs); no record is read for it. regisseur is asked
/// whether it knows the ticket: a ticket without events (a new one) is `[]`.
async fn events(inst: &Instance, id: &str) -> Resp {
    if let Err(e) = inst
        .regisseur
        .call(&json!({"op": "show", "ticket": id}))
        .await
    {
        return tool_error(&inst.regisseur, e);
    }
    let (loaded, held) = inst.metrics.with(|s| (s.regisseur.loaded, s.timeline(id)));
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
async fn metrics(app: &App, inst: &Instance, query: &[(String, String)]) -> Resp {
    let range = match param(query, "range") {
        None => Some(Range::Week),
        Some(r) => Range::parse(r),
    };
    match range {
        Some(r) => json_response(StatusCode::OK, &inst.metrics.report(app, r).await),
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
    inst: &'a Instance,
    headers: &HeaderMap,
    body: Result<Bytes, StatusCode>,
    run: F,
) -> Resp
where
    T: for<'de> Deserialize<'de>,
    F: FnOnce(&'a Instance, T) -> Fut,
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
        Ok(v) => run(inst, v).await,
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
async fn write_ticket(inst: &Instance, b: TicketBody) -> Resp {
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
    match inst.regisseur.call(&req).await {
        Ok(_) => json_response(StatusCode::OK, &json!({"ticket": b.id, "state": b.state})),
        Err(Error::Refused(m)) => refusal(m, StatusCode::UNPROCESSABLE_ENTITY),
        Err(e) => tool_error(&inst.regisseur, e),
    }
}

/// A schedule as the form writes it; regisseur checks it the way
/// `regisseur check` does, and says why when it refuses.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleBody {
    name: String,
    title: String,
    text: String,
    repo: Option<String>,
    role: Option<String>,
    cron: String,
    tz: Option<String>,
    state: String,
    followed_by: Option<String>,
}

/// `POST /api/schedules`: regisseur's `write-schedule`, a new schedule or all
/// of an old one (a pause stays as it was).
async fn write_schedule(inst: &Instance, b: ScheduleBody) -> Resp {
    if !valid_schedule(&b.name) {
        return error_response(StatusCode::BAD_REQUEST, "name isn't a schedule's name");
    }
    let mut req = json!({
        "op": "write-schedule", "name": b.name, "title": b.title, "text": b.text,
        "cron": b.cron, "state": b.state,
    });
    for (k, v) in [
        ("repo", &b.repo),
        ("role", &b.role),
        ("tz", &b.tz),
        ("followed_by", &b.followed_by),
    ] {
        if let Some(v) = v {
            req[k] = json!(v);
        }
    }
    match inst.regisseur.call(&req).await {
        Ok(_) => json_response(StatusCode::OK, &json!({"schedule": b.name})),
        Err(Error::Refused(m)) => refusal(m, StatusCode::UNPROCESSABLE_ENTITY),
        Err(e) => tool_error(&inst.regisseur, e),
    }
}

/// `POST /api/schedules/:name/pause`, `/resume` and `/delete`.
async fn change_schedule(inst: &Instance, op: &'static str, name: String) -> Resp {
    match inst
        .regisseur
        .call(&json!({"op": op, "schedule": name}))
        .await
    {
        Ok(_) => json_response(StatusCode::OK, &json!({"schedule": name})),
        Err(Error::Refused(m)) if m.starts_with("no schedule") => {
            error_response(StatusCode::NOT_FOUND, &m)
        }
        Err(Error::Refused(m)) => refusal(m, StatusCode::CONFLICT),
        Err(e) => tool_error(&inst.regisseur, e),
    }
}

/// The body of `follow` and `unfollow`: the lead ticket whose running agent follows.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LeadBody {
    lead: String,
}

/// `POST /api/tickets/:id/follow` and `/unfollow` `{lead}`: regisseur's own ops
/// of the same names, which decide whether the lead may follow.
async fn follow(inst: &Instance, op: &'static str, id: String, b: LeadBody) -> Resp {
    if !valid_ticket(&b.lead) {
        return error_response(StatusCode::BAD_REQUEST, "lead isn't a ticket id");
    }
    match inst
        .regisseur
        .call(&json!({"op": op, "ticket": id, "lead": b.lead}))
        .await
    {
        Ok(_) => json_response(StatusCode::OK, &json!({"ticket": id, "lead": b.lead})),
        Err(Error::Refused(m)) if m.starts_with("no ticket") => {
            error_response(StatusCode::NOT_FOUND, &m)
        }
        Err(Error::Refused(m)) => refusal(m, StatusCode::CONFLICT),
        Err(e) => tool_error(&inst.regisseur, e),
    }
}

/// The body of `post-review`: the lead's proposal, and the review as the human
/// has it now (the text and verdict may be edited).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PostReviewBody {
    proposal: String,
    verdict: String,
    text: String,
}

/// `POST /api/tickets/:id/post-review` `{proposal, verdict, text}`: regisseur's
/// viewer op of the same name, which decides whether the review is posted, as
/// its App, and says why not if it isn't: that reason is what the page shows.
async fn post_review(inst: &Instance, id: String, b: PostReviewBody) -> Resp {
    if !sse::valid_id(&b.proposal) {
        return error_response(StatusCode::BAD_REQUEST, "proposal isn't a message id");
    }
    match inst
        .regisseur
        .call(
            &json!({"op": "post-review", "ticket": id, "proposal": b.proposal,
            "verdict": b.verdict, "text": b.text}),
        )
        .await
    {
        Ok(_) => json_response(
            StatusCode::OK,
            &json!({"ticket": id, "proposal": b.proposal, "verdict": b.verdict}),
        ),
        Err(Error::Refused(m)) => refusal(m, StatusCode::UNPROCESSABLE_ENTITY),
        Err(e) => tool_error(&inst.regisseur, e),
    }
}

/// The body of `dismiss`: the proposal to set aside.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DismissBody {
    message: String,
}

/// `POST /api/tickets/:id/dismiss` `{message}`: regisseur's viewer op of the same name, which
/// records `ask.dismissed` for a proposed review or ticket of this ticket's, and says why not
/// for anything else (a question is answered, not dismissed).
async fn dismiss(inst: &Instance, id: String, b: DismissBody) -> Resp {
    if !sse::valid_id(&b.message) {
        return error_response(StatusCode::BAD_REQUEST, "message isn't a message id");
    }
    match inst
        .regisseur
        .call(&json!({"op": "dismiss", "ticket": id, "message": b.message}))
        .await
    {
        Ok(_) => json_response(StatusCode::OK, &json!({"ticket": id, "message": b.message})),
        Err(Error::Refused(m)) => refusal(m, StatusCode::UNPROCESSABLE_ENTITY),
        Err(e) => tool_error(&inst.regisseur, e),
    }
}

/// `POST /api/tickets/:id/queue` and `/discard`: a draft becomes queued, or is deleted.
async fn change_draft(inst: &Instance, op: &'static str, id: String) -> Resp {
    match inst.regisseur.call(&json!({"op": op, "ticket": id})).await {
        Ok(_) => {
            let state = if op == "queue" { "queued" } else { "discarded" };
            json_response(StatusCode::OK, &json!({"ticket": id, "state": state}))
        }
        Err(Error::Refused(m)) if m.starts_with("no ticket") => {
            error_response(StatusCode::NOT_FOUND, &m)
        }
        Err(Error::Refused(m)) => refusal(m, StatusCode::CONFLICT),
        Err(e) => tool_error(&inst.regisseur, e),
    }
}

fn accepted(m: &Value) -> bool {
    m["outcome"].as_str().is_none_or(|o| o == "accepted")
}

/// `POST /api/answer`: the question must be in mime's record, a `question`
/// from one of the ticket's agents to the human, accepted, with no answer
/// of the human's to it (by `refs`, or, with none, since). Then mime's `answer`, with the
/// question in its refs; mime checks the channel and the schema again.
async fn answer(inst: &Instance, b: AnswerBody) -> Resp {
    if !valid_ticket(&b.ticket) {
        return error_response(StatusCode::BAD_REQUEST, "ticket isn't a ticket id");
    }
    if !sse::valid_id(&b.question) {
        return error_response(StatusCode::BAD_REQUEST, "question isn't a message id");
    }
    if b.text.trim().is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "the answer has no text");
    }
    let conv = match conversation(inst, &b.ticket).await {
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
    let sent = inst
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
        Err(e) => tool_error(&inst.mime, e),
    }
}

/// `POST /api/note`: mime's `note` as the human to the ticket's agent, with
/// the ticket's file URL (the one regisseur's `task` carries) in `refs`, so the
/// note and the agent's reply are in the ticket's conversation.
async fn note(inst: &Instance, b: NoteBody) -> Resp {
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
    let conv = match conversation(inst, &b.ticket).await {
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
    let url = conv.task_url.as_deref().filter(|u| {
        conv.messages
            .iter()
            .filter(|m| m["from"] == "system" && m["type"] == "task")
            .flat_map(|m| m["refs"].as_array().into_iter().flatten())
            .any(|r| r == u)
    });
    let mut req = json!({
        "op": "send", "type": "note", "to": agent, "body": {"text": b.text},
    });
    if let Some(u) = url {
        req["refs"] = json!([u]);
    }
    match inst.mime.call(&req).await {
        Ok(v) => json_response(StatusCode::OK, &json!({"id": v["id"]})),
        Err(Error::Refused(m)) => json_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!({"error": m, "tool": "mime", "available": true}),
        ),
        Err(e) => tool_error(&inst.mime, e),
    }
}

/// `POST /api/stop`: regisseur's `stop`, which makes the ticket `cancelled`.
async fn stop(inst: &Instance, b: StopBody) -> Resp {
    if !valid_ticket(&b.ticket) {
        return error_response(StatusCode::BAD_REQUEST, "ticket isn't a ticket id");
    }
    match inst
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
        Err(e) => tool_error(&inst.regisseur, e),
    }
}

fn last_event_id(headers: &HeaderMap) -> Option<&str> {
    headers.get("last-event-id")?.to_str().ok()
}

/// regisseur's events, mime's records and barre's lines, merged: the one
/// stream a tab follows. The id of an event is the cursor after it:
/// `r=<regisseur id>;m=<mime id>;b=<barre id>` (a part is empty until its
/// source has sent a line).
fn stream(app: &Arc<App>, inst: &Instance, headers: &HeaderMap) -> Resp {
    let mut cursor = Cursor::new();
    let hosts = &app.barres.hosts;
    for part in last_event_id(headers).unwrap_or_default().split(';') {
        match part.split_once('=') {
            Some(("r", id)) if sse::valid_id(id) => {
                cursor.insert("regisseur".into(), id.to_string());
            }
            Some(("m", id)) if sse::valid_id(id) => {
                cursor.insert("mime".into(), id.to_string());
            }
            Some(("b", id)) if sse::valid_id(id) => {
                cursor.insert(barre_key(app, &hosts[0].name), id.to_string());
            }
            // Another host's barre: `b:NAME=ID`.
            Some((k, id)) if sse::valid_id(id) => {
                if let Some(h) = k.strip_prefix("b:").and_then(|n| app.barres.host(n)) {
                    cursor.insert(barre_key(app, &h.name), id.to_string());
                }
            }
            _ => {}
        }
    }
    // Without a cursor, all of them start from the last hour, so a reload
    // shows the recent past. (Without `after`, regisseur's and barre's
    // follow start from now and mime's from the record's start.)
    if last_event_id(headers).is_none() {
        cursor.insert("regisseur".into(), sse::ulid_ago(HISTORY));
        cursor.insert("mime".into(), sse::ulid_ago(HISTORY));
        for h in hosts {
            cursor.insert(barre_key(app, &h.name), sse::ulid_ago(HISTORY));
        }
    }
    cursor.entry("mime".into()).or_insert_with(sse::ulid_now);
    let mut sources = vec![
        Source {
            name: "regisseur",
            key: "regisseur".into(),
            host: None,
            upstream: inst.regisseur.clone(),
            request: Box::new(|after| after_request("follow", after, None)),
            keep: None,
        },
        Source {
            name: "mime",
            key: "mime".into(),
            host: None,
            upstream: inst.mime.clone(),
            request: Box::new(|after| after_request("follow", after, None)),
            keep: None,
        },
    ];
    for h in hosts {
        sources.push(barre_source(app, inst, h, None));
    }
    let names: Vec<(String, String)> = hosts
        .iter()
        .map(|h| (barre_key(app, &h.name), format!("b:{}", h.name)))
        .collect();
    sse::response(
        app,
        sources,
        cursor,
        Box::new(move |c| {
            let part =
                |k: &str, name: &str| c.get(name).map_or(String::new(), |id| format!("{k}={id}"));
            let mut out = format!(
                "{};{};{}",
                part("r", "regisseur"),
                part("m", "mime"),
                part("b", "barre")
            );
            // The other hosts' cursors, once they have one.
            for (key, k) in names.iter().skip(1) {
                if c.contains_key(key) {
                    out.push(';');
                    out.push_str(&part(k, key));
                }
            }
            out
        }),
    )
}

/// Where a host's barre keeps its id in a cursor: `barre` for the home host
/// (as before there was a pool), `barre:NAME` for another.
fn barre_key(app: &App, host: &str) -> String {
    if app.barres.home().name == host {
        "barre".into()
    } else {
        format!("barre:{host}")
    }
}

/// barre's `follow` on a host, as a source of the stream: the lines of VMs
/// the instance has had, from `vm` only if given.
fn barre_source(app: &Arc<App>, inst: &Instance, h: &Arc<BarreHost>, vm: Option<String>) -> Source {
    Source {
        name: "barre",
        key: barre_key(app, &h.name),
        host: app.barres.many().then(|| h.name.clone()),
        upstream: h.upstream.clone(),
        request: Box::new(move |after| after_request("follow", after, vm.as_deref())),
        keep: Some(barre_keep(app, inst)),
    }
}

/// Of barre's lines, those for a VM the instance has had (see [`owned_vms`]);
/// a line for a VM no instance has had shows in none. Judged by what the
/// instance's own record has folded so far.
fn barre_keep(app: &Arc<App>, inst: &Instance) -> sse::Keep {
    let (app, name) = (app.clone(), inst.name.clone());
    Box::new(move |l| {
        let (Some(vm), Some(inst)) = (l["vm"].as_str(), app.instance(&name)) else {
            return false;
        };
        inst.metrics.with(|s| s.owns(vm))
    })
}

/// The VMs of the instance: those its regisseur lists now, and those its
/// record of the last 30 days names. Best effort for the first: regisseur
/// being down leaves the record's.
async fn owned_vms(inst: &Instance) -> BTreeSet<String> {
    let mut vms = inst.metrics.with(|s| s.owned_vms());
    if let Ok(ls) = inst
        .regisseur
        .call(&json!({"op": "ls", "finished": 0}))
        .await
    {
        vms.extend(
            ls["tickets"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|t| t["agents"].as_array().into_iter().flatten())
                .filter_map(|a| a["vm"].as_str().map(String::from)),
        );
    }
    vms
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

/// `vm`, if given, must be one of the instance's: another's is a 404, as an
/// unknown one is.
async fn check_vm(inst: &Instance, vm: Option<&str>) -> Result<BTreeSet<String>, Box<Resp>> {
    let owned = owned_vms(inst).await;
    match vm {
        Some(vm) if !owned.contains(vm) => Err(Box::new(error_response(
            StatusCode::NOT_FOUND,
            "no such VM",
        ))),
        _ => Ok(owned),
    }
}

fn of_vms(owned: &BTreeSet<String>) -> impl Fn(&Value) -> bool + '_ {
    move |l| l["vm"].as_str().is_some_and(|vm| owned.contains(vm))
}

async fn egress(app: &App, inst: &Instance, query: &[(String, String)]) -> Resp {
    let vm = match vm_param(query) {
        Ok(vm) => vm,
        Err(e) => return error_response(StatusCode::BAD_REQUEST, e),
    };
    let owned = match check_vm(inst, vm.as_deref()).await {
        Ok(o) => o,
        Err(r) => return *r,
    };
    if param(query, "since").is_some() || param(query, "until").is_some() {
        return egress_counts(app, vm, &owned, query).await;
    }
    let mut want = 200;
    if let Some(n) = param(query, "n") {
        match n.parse::<u64>() {
            Ok(n) if (1..=EGRESS_MAX).contains(&n) => want = n as usize,
            _ => return error_response(StatusCode::BAD_REQUEST, "n is a number from 1 to 5000"),
        }
    }
    let mut req = json!({"op": "recent"});
    match vm {
        Some(vm) => {
            req["vm"] = json!(vm);
            req["n"] = json!(want);
        }
        // barre's last lines of every VM, of which this instance's last `want`.
        None => req["n"] = json!(EGRESS_MAX),
    }
    // Every host's, merged by time. A host that can't be reached has no
    // lines here; the Dashboard says it is unreachable.
    let mut replies = from_hosts(app, &req).await;
    let mut lines: Vec<Value> = Vec::new();
    let mut base = None;
    let mut first_error = None;
    for (_, r) in replies.drain(..) {
        match r {
            Ok(mut r) => {
                if let Some(l) = r["lines"].as_array_mut() {
                    lines.append(l);
                }
                base.get_or_insert(r);
            }
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    let Some(mut reply) = base.map(strip_ok) else {
        let up = &app.barres.home().upstream;
        return tool_error(
            up,
            first_error.unwrap_or(Error::Unavailable("barre: no host".into())),
        );
    };
    lines.retain(of_vms(&owned));
    if app.barres.many() {
        lines.sort_by_key(at_ms);
    }
    let extra = lines.len().saturating_sub(want);
    lines.drain(..extra);
    reply["lines"] = Value::Array(lines);
    json_response(StatusCode::OK, &reply)
}

/// `req` to every host's barre at once: each host's reply, or why it has none
/// (the home host's first). Each call also notes whether its host can be reached.
async fn from_hosts(app: &App, req: &Value) -> Vec<(Arc<BarreHost>, Result<Value, Error>)> {
    let tasks: Vec<_> = app
        .barres
        .hosts
        .iter()
        .map(|h| {
            let (h, req) = (h.clone(), req.clone());
            tokio::spawn(async move {
                let r = h.upstream.call(&req).await;
                (h, r)
            })
        })
        .collect();
    let mut out = Vec::new();
    for t in tasks {
        if let Ok(r) = t.await {
            out.push(r);
        }
    }
    out
}

/// The most lines of barre's record read to count a window.
const COUNT_ROOM: usize = 400_000;
/// Lines asked of barre's `log` per page when counting: its most.
const COUNT_PAGE: usize = 10_000;

/// `GET /api/egress?since=MS&until=MS&bucket=MS[&vm=]`: the window counted by endpoint
/// and bucket (see `egress.rs`), from barre's record, with the day before it read too,
/// so a new endpoint can be told. `through` is the id of the last line counted.
async fn egress_counts(
    app: &App,
    vm: Option<String>,
    owned: &BTreeSet<String>,
    query: &[(String, String)],
) -> Resp {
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
    let tasks: Vec<_> = app
        .barres
        .hosts
        .iter()
        .map(|h| {
            let (h, owned, filter) = (h.clone(), owned.clone(), filter.clone());
            tokio::spawn(async move {
                day_of_record(
                    &h.upstream,
                    "log",
                    "lines",
                    filter,
                    &of_vms(&owned),
                    ((since - day).max(0), until),
                    (COUNT_ROOM, COUNT_PAGE),
                )
                .await
            })
        })
        .collect();
    let (mut lines, mut cut, mut first_error) = (Vec::new(), false, None);
    for t in tasks {
        match t.await {
            Ok(Ok((l, c))) => {
                lines.extend(l);
                cut |= c;
            }
            Ok(Err(e)) => {
                first_error.get_or_insert(e);
            }
            Err(_) => {}
        }
    }
    // Every host unreachable: no counts at all, as with one host.
    if let Some(e) = first_error
        && app.barres.hosts.iter().all(|h| h.unreachable().is_some())
    {
        return tool_error(&app.barres.home().upstream, e);
    }
    if app.barres.many() {
        lines.sort_by_key(at_ms);
    }
    // Ids are ULIDs, in time order whichever host made them: the page adds
    // what the stream brings after the newest one.
    let through = lines
        .iter()
        .filter_map(|l| l["id"].as_str())
        .max()
        .map(String::from);
    let mut out = crate::egress::count(&lines, since, until, bucket);
    out["truncated"] = json!(cut);
    out["through"] = json!(through);
    json_response(StatusCode::OK, &out)
}

/// barre's `follow`, of one VM of the instance or all of them; the id of an
/// event is barre's line id.
async fn egress_stream(
    app: &Arc<App>,
    inst: &Instance,
    query: &[(String, String)],
    headers: &HeaderMap,
) -> Resp {
    let vm = match vm_param(query) {
        Ok(vm) => vm,
        Err(e) => return error_response(StatusCode::BAD_REQUEST, e),
    };
    if vm.is_some()
        && let Err(r) = check_vm(inst, vm.as_deref()).await
    {
        return *r;
    }
    // `after` is a cursor, `ID` for the home host's, or with the pool's other
    // hosts `ID` for the home host and `b:NAME=ID;...` after it.
    let mut cursor = Cursor::new();
    let after = last_event_id(headers).or(param(query, "after"));
    let hosts = &app.barres.hosts;
    for (i, part) in after.unwrap_or_default().split(';').enumerate() {
        let (host, id) = match part.split_once('=') {
            Some((k, id)) => (k.strip_prefix("b:").and_then(|n| app.barres.host(n)), id),
            None if i == 0 => (Some(&hosts[0]), part),
            None => (None, part),
        };
        if let Some(h) = host
            && sse::valid_id(id)
        {
            cursor.insert(barre_key(app, &h.name), id.to_string());
        }
    }
    let sources: Vec<Source> = hosts
        .iter()
        .map(|h| barre_source(app, inst, h, vm.clone()))
        .collect();
    let names: Vec<String> = hosts.iter().map(|h| barre_key(app, &h.name)).collect();
    sse::response(
        app,
        sources,
        cursor,
        Box::new(move |c| {
            let mut out = c.get("barre").cloned().unwrap_or_default();
            for key in names.iter().skip(1) {
                if let Some(id) = c.get(key) {
                    let host = key.strip_prefix("barre:").unwrap_or(key);
                    out.push_str(&format!(";b:{host}={id}"));
                }
            }
            out
        }),
    )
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
    keep: &(dyn Fn(&Value) -> bool + Sync),
    (start, end): (i64, i64),
    (room, page): (usize, usize),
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
            if ms < start || !keep(l) {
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
async fn history(app: &App, inst: &Instance, query: &[(String, String)]) -> Resp {
    let Some(bounds) = param(query, "day").and_then(day_bounds) else {
        return error_response(StatusCode::BAD_REQUEST, "day is a date, YYYY-MM-DD");
    };
    let day = param(query, "day").unwrap_or_default();
    let reg = day_of_record(
        &inst.regisseur,
        "events",
        "events",
        json!({}),
        &|_| true,
        bounds,
        (HISTORY_CAP, DAY_PAGE),
    )
    .await;
    let (reg, reg_cut) = match reg {
        Ok(r) => r,
        Err(e) => return tool_error(&inst.regisseur, e),
    };
    let mim = day_of_record(
        &inst.mime,
        "log",
        "lines",
        json!({}),
        &|_| true,
        bounds,
        (HISTORY_CAP - reg.len(), DAY_PAGE),
    )
    .await;
    let (mim, mim_cut) = match mim {
        Ok(r) => r,
        Err(e) => return tool_error(&inst.mime, e),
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
    let owned = owned_vms(inst).await;
    let tasks: Vec<_> = app
        .barres
        .hosts
        .iter()
        .map(|h| {
            let (h, owned) = (h.clone(), owned.clone());
            tokio::spawn(async move {
                day_of_record(
                    &h.upstream,
                    "log",
                    "lines",
                    json!({"refused": true}),
                    &of_vms(&owned),
                    bounds,
                    (HISTORY_CAP, DAY_PAGE),
                )
                .await
            })
        })
        .collect();
    let (mut refused, mut cut, mut error, mut any) = (Vec::new(), false, None, false);
    for t in tasks {
        match t.await {
            Ok(Ok((l, c))) => {
                refused.extend(l);
                cut |= c;
                any = true;
            }
            Ok(Err(e)) => {
                error.get_or_insert(e);
            }
            Err(_) => {}
        }
    }
    if app.barres.many() {
        refused.sort_by_key(at_ms);
    }
    let barre = match error {
        Some(e) if !any => json!({"available": false, "error": format!("{e:?}"), "lines": []}),
        _ => json!({
            "available": true, "truncated": cut,
            "lines": refused.into_iter().map(|l| item("barre", l)).collect::<Vec<_>>(),
        }),
    };
    json_response(
        StatusCode::OK,
        &json!({
            "day": day, "cap": HISTORY_CAP, "count": lines.len(),
            "truncated": reg_cut || mim_cut, "lines": lines, "barre": barre,
        }),
    )
}

/// `s` with each `%XX` replaced by its byte, if the result is UTF-8; `s` as
/// it is otherwise (the route's own checks then refuse it).
pub fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h << 4 | l);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}
