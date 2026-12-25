//! `GET /api/egress?since=&until=&bucket=` (docs/design/web-app.md, the egress panel):
//! barre's record of a window counted by endpoint and bucket, for a window with too many
//! lines to send. An endpoint is the name barre handed out, else the address and the
//! name asked for; a lookup and a connection to a name are one endpoint. The page adds
//! what the stream brings after `through`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

/// The most buckets across a window.
pub const MAX_BUCKETS: i64 = 200;
/// The most agents named in one endpoint.
const MAX_AGENTS: usize = 200;

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// What a line was headed for, as the page's `barreTarget` names it, without the port.
pub fn endpoint_of(l: &Value) -> String {
    let name = text(&l["name"]);
    if !name.is_empty() {
        return name.to_string();
    }
    let asked = match text(&l["sni"]) {
        "" => text(&l["host"]),
        s => s,
    };
    let dest = text(&l["dest"]);
    let mut out = dest.to_string();
    if !asked.is_empty() && asked != dest {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!("({asked})"));
    }
    out
}

#[derive(Default)]
struct Row {
    ports: BTreeSet<u64>,
    conn: Vec<u64>,
    refused: Vec<u64>,
    bytes: Option<u64>,
    last: i64,
    before: bool,
    reason: String,
    agents: BTreeSet<String>,
    /// The pool hosts the lines came from; none with one host.
    hosts: BTreeSet<String>,
}

/// Counts `lines` (barre's, oldest first) over `[since, until)` in buckets of `bucket` ms;
/// lines before `since` only tell which endpoints were there before.
pub fn count(lines: &[Value], since: i64, until: i64, bucket: i64) -> Value {
    let n = ((until - since + bucket - 1) / bucket).clamp(1, MAX_BUCKETS) as usize;
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    for l in lines {
        let event = text(&l["event"]);
        if !matches!(event, "connect" | "dns" | "close") {
            continue;
        }
        let key = endpoint_of(l);
        if key.is_empty() {
            continue;
        }
        let at = crate::api::at_ms(l);
        if at >= until {
            continue;
        }
        let r = rows.entry(key).or_default();
        if at < since {
            r.before = true;
            continue;
        }
        if r.conn.is_empty() {
            r.conn = vec![0; n];
            r.refused = vec![0; n];
        }
        let i = (((at - since) / bucket) as usize).min(n - 1);
        if event == "close" {
            let b = l["bytes_up"].as_u64().unwrap_or(0) + l["bytes_down"].as_u64().unwrap_or(0);
            if l["bytes_up"].is_u64() || l["bytes_down"].is_u64() {
                r.bytes = Some(r.bytes.unwrap_or(0) + b);
            }
            continue;
        }
        r.conn[i] += 1;
        if l["decision"].as_str().is_some_and(|d| d != "allow") {
            r.refused[i] += 1;
            r.reason = text(&l["reason"]).to_string();
        }
        if let Some(p) = l["port"].as_u64().filter(|_| event != "dns") {
            r.ports.insert(p);
        }
        r.last = r.last.max(at);
        if let Some(h) = l[crate::upstream::HOST_FIELD].as_str() {
            r.hosts.insert(h.to_string());
        }
        if r.agents.len() < MAX_AGENTS {
            r.agents.insert(text(&l["vm"]).to_string());
        }
    }
    let endpoints: Vec<Value> = rows
        .into_iter()
        .filter(|(_, r)| !r.conn.is_empty())
        .map(|(key, r)| {
            let mut e = json!({
                "key": key, "ports": r.ports, "conn": r.conn, "refused": r.refused,
                "bytes": r.bytes, "last": r.last, "before": r.before,
                "reason": r.reason, "agents": r.agents,
            });
            // Only with a pool: with one host, the same as before.
            if !r.hosts.is_empty() {
                e["hosts"] = json!(r.hosts);
            }
            e
        })
        .collect();
    json!({"since": since, "until": until, "bucket": bucket, "buckets": n, "endpoints": endpoints})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64) -> String {
        let s = ms / 1000;
        format!(
            "1970-01-01T{:02}:{:02}:{:02}Z",
            s / 3600,
            s / 60 % 60,
            s % 60
        )
    }

    #[test]
    fn counts_by_endpoint_and_bucket() {
        let l = |ms: i64, v: Value| {
            let mut v = v;
            v["at"] = json!(at(ms));
            v
        };
        let lines = vec![
            l(
                1000,
                json!({"event": "dns", "vm": "a", "name": "x.io", "decision": "allow"}),
            ),
            l(
                3_600_000 + 1000,
                json!({"event": "dns", "vm": "a", "name": "x.io", "decision": "allow"}),
            ),
            l(
                3_600_000 + 2000,
                json!({"event": "connect", "vm": "a", "name": "x.io", "port": 443, "decision": "allow"}),
            ),
            l(
                3_600_000 + 9000,
                json!({"event": "close", "vm": "a", "name": "x.io", "port": 443, "bytes_up": 5, "bytes_down": 7}),
            ),
            l(
                3_600_000 + 70_000,
                json!({"event": "connect", "vm": "b", "name": "x.io", "port": 22, "decision": "refuse", "reason": "port"}),
            ),
            l(
                3_600_000 + 80_000,
                json!({"event": "connect", "vm": "b", "dest": "1.2.3.4:80", "host": "h", "decision": "allow"}),
            ),
            l(3_600_000 + 90_000, json!({"event": "policy"})),
        ];
        let out = count(&lines, 3_600_000, 3_600_000 + 120_000, 60_000);
        assert_eq!(out["buckets"], 2);
        let e = &out["endpoints"];
        assert_eq!(e[0]["key"], "1.2.3.4:80 (h)");
        assert_eq!(e[0]["before"], false);
        assert_eq!(e[1]["key"], "x.io");
        assert_eq!(e[1]["conn"], json!([2, 1]));
        assert_eq!(e[1]["refused"], json!([0, 1]));
        assert_eq!(e[1]["bytes"], 12);
        assert_eq!(e[1]["before"], true);
        assert_eq!(e[1]["ports"], json!([22, 443]));
        assert_eq!(e[1]["agents"], json!(["a", "b"]));
        assert_eq!(e[1]["reason"], "port");
    }
}
