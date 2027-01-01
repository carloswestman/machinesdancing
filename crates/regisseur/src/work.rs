//! Clones regisseur keeps: the instance repo, which it only reads, and the
//! work repo, where it commits each ticket's state. A clone never keeps
//! anything of its own: each sync makes it what the remote has, and a push
//! that's refused is dropped and worked out again on the next pass.

use std::path::{Path, PathBuf};

use tokio::process::Command;

pub struct Checkout {
    pub url: String,
    pub dir: PathBuf,
    /// More git configuration for every command (key, value): none, but for
    /// tests, which point the URL at a repo of their own.
    pub config: Vec<(String, String)>,
}

/// What `git push` came to.
#[derive(Debug, PartialEq)]
pub enum Pushed {
    Yes,
    /// Someone pushed first; the clone is back to what the remote has.
    Behind,
}

fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

impl Checkout {
    pub fn new(url: &str, dir: &Path) -> Checkout {
        Checkout {
            url: url.to_string(),
            dir: dir.to_path_buf(),
            config: Vec::new(),
        }
    }

    /// Runs git with `token` for github.com, in the environment, never on
    /// a command line, and returns its output.
    async fn git(&self, token: &str, args: &[&str], cwd: bool) -> Result<String, String> {
        let header = format!(
            "Authorization: Basic {}",
            base64(format!("x-access-token:{token}").as_bytes())
        );
        let mut cmd = Command::new("git");
        if cwd {
            cmd.current_dir(&self.dir);
        }
        let cmd = cmd
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CONFIG_COUNT", (1 + self.config.len()).to_string())
            .env("GIT_CONFIG_KEY_0", "http.https://github.com/.extraheader")
            .env("GIT_CONFIG_VALUE_0", header);
        for (i, (k, v)) in self.config.iter().enumerate() {
            cmd.env(format!("GIT_CONFIG_KEY_{}", i + 1), k)
                .env(format!("GIT_CONFIG_VALUE_{}", i + 1), v);
        }
        let out = cmd.output().await.map_err(|e| format!("git: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(format!(
                "git {}: {}",
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }

    /// Clones, or fetches and resets to the remote's default branch.
    pub async fn sync(&self, token: &str) -> Result<(), String> {
        if !self.dir.join(".git").exists() {
            let dir = self.dir.to_string_lossy();
            self.git(token, &["clone", "--quiet", &self.url, &dir], false)
                .await?;
            return Ok(());
        }
        self.git(token, &["fetch", "--quiet", "--prune", "origin"], true)
            .await?;
        // A clone of an empty repo has no origin/HEAD, and doesn't get one
        // when the first commit comes: ask the remote. Still empty, there's
        // nothing to reset to, and no tickets.
        if self
            .git(
                token,
                &["rev-parse", "--verify", "--quiet", "origin/HEAD"],
                true,
            )
            .await
            .is_err()
            && self
                .git(token, &["remote", "set-head", "origin", "--auto"], true)
                .await
                .is_err()
        {
            return Ok(());
        }
        self.git(token, &["reset", "--quiet", "--hard", "origin/HEAD"], true)
            .await?;
        self.git(token, &["clean", "--quiet", "-fdx"], true).await?;
        Ok(())
    }

    /// The commit the clone is at (full).
    pub async fn head(&self) -> Option<String> {
        let out = Command::new("git")
            .current_dir(&self.dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .await
            .ok()?;
        let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !sha.is_empty()).then_some(sha)
    }

    /// The commit that last touched `path` (relative to the clone), if any.
    pub async fn last_commit(&self, path: &str) -> Option<String> {
        let out = Command::new("git")
            .current_dir(&self.dir)
            .args(["log", "-1", "--format=%H", "--", path])
            .output()
            .await
            .ok()?;
        let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !sha.is_empty()).then_some(sha)
    }

    /// Commits `path` (relative to the clone), as `author`.
    pub async fn commit(
        &self,
        token: &str,
        path: &str,
        message: &str,
        author: (&str, &str),
    ) -> Result<(), String> {
        self.git(token, &["add", "--", path], true).await?;
        let name = format!("user.name={}", author.0);
        let email = format!("user.email={}", author.1);
        self.git(
            token,
            &[
                "-c", &name, "-c", &email, "commit", "--quiet", "-m", message, "--", path,
            ],
            true,
        )
        .await
        .map(drop)
    }

    /// Pushes what's committed. If the remote moved on, drops it and
    /// syncs: the next pass works it out again.
    pub async fn push(&self, token: &str) -> Result<Pushed, String> {
        let ahead = self
            .git(token, &["rev-list", "--count", "origin/HEAD..HEAD"], true)
            .await?;
        if ahead.trim() == "0" {
            return Ok(Pushed::Yes);
        }
        let branch = self
            .git(token, &["rev-parse", "--abbrev-ref", "origin/HEAD"], true)
            .await?;
        let branch = branch.trim().trim_start_matches("origin/");
        let refspec = format!("HEAD:refs/heads/{branch}");
        match self
            .git(token, &["push", "--quiet", "origin", &refspec], true)
            .await
        {
            Ok(_) => {
                self.git(token, &["fetch", "--quiet", "origin"], true)
                    .await?;
                Ok(Pushed::Yes)
            }
            Err(e)
                if e.contains("rejected")
                    || e.contains("fetch first")
                    || e.contains("non-fast-forward") =>
            {
                self.sync(token).await?;
                Ok(Pushed::Behind)
            }
            Err(e) => {
                self.sync(token).await?;
                Err(e)
            }
        }
    }

    /// The tickets: `tickets/<id>.md`, by id, as written.
    pub fn tickets(&self) -> Vec<(String, String)> {
        self.files("tickets")
    }

    /// The schedules: `schedules/<name>.md`, by name, as written.
    pub fn schedules(&self) -> Vec<(String, String)> {
        self.files("schedules")
    }

    fn files(&self, sub: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(self.dir.join(sub)) else {
            return out;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "md")
                && let (Some(id), Ok(raw)) = (p.file_stem(), std::fs::read_to_string(&p))
            {
                out.push((id.to_string_lossy().into_owned(), raw));
            }
        }
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_as_git_wants_it() {
        assert_eq!(base64(b"x-access-token:abc"), "eC1hY2Nlc3MtdG9rZW46YWJj");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b""), "");
    }
}
