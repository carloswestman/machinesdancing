//! GitHub's API, as regisseur's App: the pull requests from tickets'
//! branches, polled with conditional requests, so a poll that finds nothing
//! new doesn't count against the rate limit
//! (docs/design/regisseur.md#why-a-reconcile-loop).

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use serde::Serialize;
use serde_json::Value;
use tokio_rustls::TlsConnector;

use crate::host::Host;

const API: &str = "api.github.com";
const TIMEOUT: Duration = Duration::from_secs(30);
const BODY_LIMIT: usize = 8 << 20;
/// Tokens last an hour; a new one after this.
const TOKEN_LIFE: Duration = Duration::from_secs(50 * 60);

static TLS: LazyLock<Arc<ClientConfig>> = LazyLock::new(|| {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let mut config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Arc::new(config)
});

pub struct Response {
    pub status: u16,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}

/// One request to the API, on its own connection.
pub async fn request(
    method: Method,
    path: &str,
    token: Option<&str>,
    etag: Option<&str>,
    body: Option<&Value>,
) -> Result<Response, String> {
    let what = format!("GitHub {method} {path}");
    let go = async {
        let tcp = tokio::net::TcpStream::connect((API, 443))
            .await
            .map_err(|e| e.to_string())?;
        let tls = TlsConnector::from(TLS.clone())
            .connect(ServerName::try_from(API).unwrap(), tcp)
            .await
            .map_err(|e| e.to_string())?;
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|e| e.to_string())?;
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(method.clone())
            .uri(path)
            .header("host", API)
            .header("user-agent", "regisseur")
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28");
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        if let Some(e) = etag {
            req = req.header("if-none-match", e);
        }
        let payload = match body {
            Some(b) => {
                req = req.header("content-type", "application/json");
                Bytes::from(serde_json::to_vec(b).unwrap())
            }
            None => Bytes::new(),
        };
        let resp = sender
            .send_request(req.body(Full::new(payload)).map_err(|e| e.to_string())?)
            .await
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(String::from);
        let body = Limited::new(resp.into_body(), BODY_LIMIT)
            .collect()
            .await
            .map_err(|e| e.to_string())?
            .to_bytes()
            .to_vec();
        Ok::<_, String>(Response { status, etag, body })
    };
    match tokio::time::timeout(TIMEOUT, go).await {
        Ok(Ok(r)) => Ok(r),
        Ok(Err(e)) => Err(format!("{what}: {e}")),
        Err(_) => Err(format!("{what}: no answer in {}s", TIMEOUT.as_secs())),
    }
}

/// A pull request, as regisseur needs it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Pull {
    pub url: String,
    pub number: u64,
    pub open: bool,
    pub merged: bool,
    /// The commit at its head.
    pub head: String,
    /// Who opened it: `example-worker[bot]` for a role's App.
    pub author: String,
}

pub fn pulls(body: &[u8]) -> Result<Vec<Pull>, String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| format!("pull requests: {e}"))?;
    let list = v.as_array().ok_or("pull requests: not a list")?;
    Ok(list
        .iter()
        .filter_map(|p| {
            Some(Pull {
                url: p["html_url"].as_str()?.to_string(),
                number: p["number"].as_u64()?,
                open: p["state"] == "open",
                merged: p["merged_at"].is_string(),
                head: p["head"]["sha"].as_str()?.to_string(),
                author: p["user"]["login"].as_str()?.to_string(),
            })
        })
        .collect())
}

/// regisseur's App on GitHub: tokens for it, minted on the host and kept
/// until they're near their end, and the answers to its polls.
pub struct GitHub {
    pub app: String,
    host: Host,
    tokens: HashMap<(String, bool), (String, Instant)>,
    seen: HashMap<String, (String, Vec<u8>)>,
    /// Set in a test: answers from memory, and nothing leaves the process.
    pub fake: Option<Fake>,
}

/// What a test's GitHub says, in place of GitHub's API.
#[derive(Default)]
pub struct Fake {
    /// Every pull request, whatever branch is asked for.
    pub pulls: Vec<Pull>,
    /// The reviews of every pull request.
    pub reviews: Vec<Review>,
    /// The commit at the head of every repo's default branch.
    pub head: Option<String>,
    /// Bot ids by App name.
    pub bots: HashMap<String, u64>,
    /// When set, every call that would reach GitHub fails with this.
    pub error: Option<String>,
    /// When set, posting a review fails with this, as GitHub's refusal.
    pub post_error: Option<String>,
    /// The reviews posted: the path and the body of each request.
    pub posted: Vec<(String, Value)>,
}

impl Fake {
    fn check(&self) -> Result<(), String> {
        match &self.error {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }
}

impl GitHub {
    pub fn new(app: &str, host: Host) -> GitHub {
        GitHub {
            app: app.to_string(),
            host,
            tokens: HashMap::new(),
            seen: HashMap::new(),
            fake: None,
        }
    }

    /// A GitHub for tests: it answers from what the test sets in `fake`.
    pub fn fake(app: &str, host: Host) -> GitHub {
        GitHub {
            fake: Some(Fake::default()),
            ..GitHub::new(app, host)
        }
    }

    /// A token for `repo`: write, or read only.
    pub async fn token(&mut self, repo: &str, read: bool) -> Result<String, String> {
        let key = (repo.to_string(), read);
        if let Some((t, at)) = self.tokens.get(&key)
            && at.elapsed() < TOKEN_LIFE
        {
            return Ok(t.clone());
        }
        let t = self.host.github_token(&self.app, repo, read).await?;
        self.tokens.insert(key, (t.clone(), Instant::now()));
        Ok(t)
    }

    /// GET `path` on `repo`'s behalf, read only, with what GitHub said
    /// last unless `fresh`: an unchanged answer costs nothing.
    async fn get(&mut self, repo: &str, path: String, fresh: bool) -> Result<Vec<u8>, String> {
        let token = self.token(repo, true).await?;
        let etag = if fresh {
            None
        } else {
            self.seen.get(&path).map(|(e, _)| e.clone())
        };
        let r = request(Method::GET, &path, Some(&token), etag.as_deref(), None).await?;
        match r.status {
            200 => {
                if let Some(e) = r.etag {
                    self.seen.insert(path, (e, r.body.clone()));
                }
                Ok(r.body)
            }
            304 => Ok(self.seen[&path].1.clone()),
            s => Err(format!(
                "GitHub GET {path}: {s}: {}",
                String::from_utf8_lossy(&r.body)
                    .chars()
                    .take(300)
                    .collect::<String>()
            )),
        }
    }

    /// The pull requests from `branch` on `repo`, newest first. With
    /// `fresh`, asks again rather than trusting what GitHub said last.
    pub async fn pulls_from(
        &mut self,
        repo: &str,
        branch: &str,
        fresh: bool,
    ) -> Result<Vec<Pull>, String> {
        if let Some(f) = &self.fake {
            f.check()?;
            return Ok(f.pulls.clone());
        }
        let owner = repo.split('/').next().unwrap();
        let path = format!(
            "/repos/{repo}/pulls?state=all&per_page=20&head={owner}:{}",
            branch.replace('/', "%2F")
        );
        let mut list = pulls(&self.get(repo, path, fresh).await?)?;
        list.sort_by_key(|p| std::cmp::Reverse(p.number));
        Ok(list)
    }

    /// The reviews of pull request `number`, oldest first.
    pub async fn reviews(&mut self, repo: &str, number: u64) -> Result<Vec<Review>, String> {
        if let Some(f) = &self.fake {
            f.check()?;
            return Ok(f.reviews.clone());
        }
        let path = format!("/repos/{repo}/pulls/{number}/reviews?per_page=100");
        reviews(&self.get(repo, path, false).await?)
    }

    /// Posts a review on pull request `number` of `repo`, as the App, with a
    /// token minted for this call: `event` is APPROVE, REQUEST_CHANGES or
    /// COMMENT. The review's URL, or GitHub's own words if it refused.
    pub async fn post_review(
        &mut self,
        repo: &str,
        number: u64,
        commit: &str,
        event: &str,
        body: &str,
    ) -> Result<String, String> {
        let path = format!("/repos/{repo}/pulls/{number}/reviews");
        let payload = serde_json::json!({"commit_id": commit, "event": event, "body": body});
        if let Some(f) = &mut self.fake {
            f.check()?;
            if let Some(e) = &f.post_error {
                return Err(e.clone());
            }
            f.posted.push((path.clone(), payload));
            let id = f.reviews.iter().map(|r| r.id).max().unwrap_or(0) + 1;
            let url = format!("https://github.com/{repo}/pull/{number}#pullrequestreview-{id}");
            f.reviews.push(Review {
                id,
                url: url.clone(),
                author: format!("{}[bot]", self.app),
                state: match event {
                    "APPROVE" => "APPROVED",
                    "REQUEST_CHANGES" => "CHANGES_REQUESTED",
                    _ => "COMMENTED",
                }
                .into(),
            });
            return Ok(url);
        }
        let token = self.host.github_review_token(&self.app, repo).await?;
        let r = request(Method::POST, &path, Some(&token), None, Some(&payload)).await?;
        let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
        if !(200..300).contains(&r.status) {
            return Err(refusal(r.status, &v, &r.body));
        }
        Ok(v["html_url"].as_str().map_or_else(
            || format!("https://github.com/{repo}/pull/{number}"),
            String::from,
        ))
    }

    /// The commit at the head of `repo`'s default branch.
    pub async fn head(&mut self, repo: &str) -> Result<String, String> {
        if let Some(f) = &self.fake {
            f.check()?;
            return f
                .head
                .clone()
                .ok_or_else(|| format!("{repo}'s head: not set"));
        }
        let body = self
            .get(repo, format!("/repos/{repo}/commits/HEAD"), false)
            .await?;
        let v: Value = serde_json::from_slice(&body).map_err(|e| format!("{repo}'s head: {e}"))?;
        v["sha"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| format!("{repo}'s head: no sha"))
    }
}

/// GitHub's words for a refusal: its message, and what it says is wrong.
fn refusal(status: u16, v: &Value, body: &[u8]) -> String {
    let mut words = v["message"]
        .as_str()
        .map(String::from)
        .unwrap_or_else(|| String::from_utf8_lossy(body).chars().take(300).collect());
    if let Some(errors) = v["errors"].as_array() {
        for e in errors {
            let e = e
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| e.to_string());
            words.push_str(&format!("; {e}"));
        }
    }
    format!("GitHub refused the review ({status}): {words}")
}

/// A review of a pull request.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Review {
    pub id: u64,
    pub url: String,
    pub author: String,
    /// GitHub's: APPROVED, CHANGES_REQUESTED, COMMENTED, DISMISSED, PENDING.
    pub state: String,
}

pub fn reviews(body: &[u8]) -> Result<Vec<Review>, String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| format!("reviews: {e}"))?;
    let list = v.as_array().ok_or("reviews: not a list")?;
    Ok(list
        .iter()
        .filter_map(|r| {
            Some(Review {
                id: r["id"].as_u64()?,
                url: r["html_url"].as_str()?.to_string(),
                author: r["user"]["login"].as_str()?.to_string(),
                state: r["state"].as_str()?.to_string(),
            })
        })
        .collect())
}

/// The numeric id of an App's bot user, for commits GitHub links to it.
async fn real_bot_id(app: &str) -> Result<u64, String> {
    let r = request(
        Method::GET,
        &format!("/users/{app}%5Bbot%5D"),
        None,
        None,
        None,
    )
    .await?;
    if r.status != 200 {
        return Err(format!("GitHub has no user {app}[bot] ({})", r.status));
    }
    let v: Value = serde_json::from_slice(&r.body).map_err(|e| e.to_string())?;
    v["id"]
        .as_u64()
        .ok_or_else(|| format!("{app}[bot] has no id"))
}

impl GitHub {
    /// The numeric id of an App's bot user.
    pub async fn bot_id(&self, app: &str) -> Result<u64, String> {
        if let Some(f) = &self.fake {
            f.check()?;
            return f
                .bots
                .get(app)
                .copied()
                .ok_or_else(|| format!("GitHub has no user {app}[bot]"));
        }
        real_bot_id(app).await
    }
}

/// How an App's bot signs commits: `name`, and its email.
pub fn bot_email(app: &str, id: u64) -> String {
    format!("{id}+{app}[bot]@users.noreply.github.com")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pull_requests() {
        let body = br#"[{"html_url":"https://github.com/o/r/pull/7","number":7,"state":"closed",
            "merged_at":"2026-11-28T10:00:00Z","head":{"sha":"abc","ref":"ticket/x"},
            "user":{"login":"example-worker[bot]"}},
            {"html_url":"https://github.com/o/r/pull/8","number":8,"state":"open","merged_at":null,
            "head":{"sha":"def"},"user":{"login":"someone"}}]"#;
        let p = pulls(body).unwrap();
        assert_eq!(p.len(), 2);
        assert!(p[0].merged && !p[0].open);
        assert_eq!(p[0].author, "example-worker[bot]");
        assert!(p[1].open && !p[1].merged);
        assert!(pulls(b"{}").is_err());
    }

    #[test]
    fn reads_reviews() {
        let body = br#"[{"id":11,"html_url":"https://github.com/o/r/pull/7#pullrequestreview-11",
            "user":{"login":"reviewer"},"state":"CHANGES_REQUESTED","body":"Shorter."},
            {"id":12,"html_url":"u","user":{"login":"reviewer"},"state":"APPROVED"}]"#;
        let r = reviews(body).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].id, r[0].state.as_str()), (11, "CHANGES_REQUESTED"));
    }
}

#[cfg(test)]
mod fake_tests {
    use super::*;

    #[tokio::test]
    async fn a_fake_answers_from_memory_and_fails_when_told() {
        let mut gh = GitHub::fake("app", Host::default());
        let f = gh.fake.as_mut().unwrap();
        f.bots.insert("app".into(), 7);
        f.head = Some("abc".into());
        assert!(
            gh.pulls_from("o/r", "ticket/x", true)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(gh.reviews("o/r", 1).await.unwrap().is_empty());
        assert_eq!(gh.head("o/r").await.unwrap(), "abc");
        assert_eq!(gh.bot_id("app").await.unwrap(), 7);
        gh.fake.as_mut().unwrap().error = Some("down".into());
        assert_eq!(gh.bot_id("app").await, Err("down".into()));
        assert!(gh.pulls_from("o/r", "ticket/x", true).await.is_err());
    }
}
