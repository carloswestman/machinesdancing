# Running Claude Code in a VM

Claude Code runs in a jete VM on the host, behind barre, on your Claude subscription. The VM may
reach `api.anthropic.com` and whatever else you allow, by name, and nothing else. Every
connection it makes, or is refused, is in barre's log.

This is steps 3 and 4 of the build order ([build-order.md](../build-order.md)): one agent,
started by hand, working on a repo.

## What you need

- barre installed on the host (`scripts/install-barre`; see [development.md](development.md#running-barre)).
- A guest image with Claude Code. `scripts/build-rootfs` adds it: the stable release, or the one
  `CLAUDE_CODE_VERSION` names (`stable`, `latest` or a version number), checked against its release
  manifest. It runs as the unprivileged user `agent`, and doesn't update itself.
- A token for your subscription, kept on the Mac. Once:

```bash
claude setup-token        # signs in with your subscription; prints a long-lived token. Copy it.
mkdir -p ~/.config/machinesdancing
pbpaste > ~/.config/machinesdancing/claude-token
chmod 600 ~/.config/machinesdancing/claude-token
```

## Running a prompt

From the repo, on the Mac:

```bash
scripts/claude-vm "what is in your home directory?"   # boots a VM; prints its id last
scripts/claude-vm --vm ID "and now?"                  # the same VM again: files it wrote are still there
```

`claude-vm` boots the VM with `barre-vm run api.anthropic.com@claude`, gives barre your token as
the credential `claude`, then runs
`claude -p --dangerously-skip-permissions PROMPT` in it as `agent`. There are no permission
prompts: the VM and barre are what contain it, not Claude Code's own checks.

The token never enters the VM. It goes over ssh's stdin to barre's credentials on the host (in
`/run`, memory only, readable by barre alone), never on a command line. Claude Code in the VM holds
a placeholder; barre terminates its TLS to `api.anthropic.com` with a certificate from its own
authority, which the guest image trusts, and sets the real token on each request
([barre.md](../design/barre.md#g2-credentials)). Anything in the VM can still use the token,
through barre, toward `api.anthropic.com`; nothing in it can read it or take it elsewhere.

That needs barre's certificate authority in the guest image: install barre
(`scripts/install-barre`, which makes it once) before building the image (`scripts/build-rootfs`,
which stops without it), and rebuild the image if the authority is ever made anew.

## Letting it reach more

`CLAUDE_VM_ALLOW` adds barre rules, space-separated, when the VM boots:

```bash
CLAUDE_VM_ALLOW="github.com:22,443 *.githubusercontent.com" scripts/claude-vm "clone ... and ..."
```

To change what a running VM may reach, replace its whole policy on the host. `barre ls` shows each
VM's host-side address, which `allow` takes:

```bash
sudo barre ls
sudo barre allow 10.200.0.5 --vm ID api.anthropic.com github.com:22,443
```

Rules are `NAME`, `*.NAME` or `ADDRESS[/PREFIX]`, then optionally `:PORT[,PORT...]`; port 443 when
none is given ([barre.md](../design/barre.md#policies)).

## Working on a repo

With an instance ([instances.md](../design/instances.md)), the agent works on one of its repos with
`git` and `gh`, as the role's GitHub App, and delivers a pull request
([repo-access.md](../design/repo-access.md)). Once:

1. Create the role's App: `scripts/create-github-app NAME`, then install it on the repos the role
   works on, and only those.
2. Put its key on the host: apply `site.yml` (the `credentials` role; `scripts/md-ansible site.yml`), then
   `scripts/install-github-app NAME`. Check with
   `ssh "$MD_HOST" 'sudo github-token NAME OWNER/REPO >/dev/null && echo ok'`.
3. Protect the repo's `main` with a ruleset: restrict updates, with only Repository admin (you)
   allowed to bypass, for pull requests; changes only by pull request, with a code owner's review;
   you the only code owner. Restricting updates is what keeps merging yours: the App's permissions
   let it approve and merge ([why](../design/repo-access.md#why-restricting-updates-not-only-reviews)).
   Protect release tags with a tag ruleset on `v*`: restrict creations, updates and deletions,
   with only Repository admin allowed to bypass. A `v*` tag starts a release, so only you can
   release.
4. Make the instance: a directory, best a private repo of its own, outside this one, with an
   `instance.toml`:

```toml
name = "mine"

[roles.worker]
github_app = "NAME"
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api", "*.githubusercontent.com"]

[[repos]]
url = "https://github.com/OWNER/REPO"
roles = ["worker"]
```

Then:

```bash
export MD_INSTANCE=~/path/to/instance
scripts/claude-vm "Fix the typo in README.md's first paragraph."
scripts/claude-vm --role worker --repo OWNER/REPO "..."    # when there is more than one
```

The rules name the credentials `claude-vm` gives barre: `claude`, `github-git` and `github-api`;
it stops if one is missing. `claude-vm` boots the VM with the role's `allow` rules, mints the App's
token on the host and gives it to barre there (it never reaches the Mac, nor the VM), and tells
Claude Code which repo it works on and that its work goes in a pull request. The token lasts an
hour; `claude-vm` replaces it every 50 minutes while Claude Code runs. Commits are authored by the
App's bot, as `ROLE (µVM ID)`.

## Talking to it: mime

With a `[mime]` section in the instance ([instances.md](../design/instances.md#format)), the VM is
on mime, the message bus ([mime.md](../design/mime.md)), and the agent can ask you a question in
the middle of its work. That needs mime on the host (`scripts/install-mime`) and a guest image with
it (`scripts/build-rootfs`).

`claude-vm` attaches the VM in its role, then runs Claude Code turn by turn. When the agent asks
(`mime send question --to human`, as its skill teaches), it ends its turn, and `claude-vm` says so
and waits:

```bash
ssh "$MD_HOST" sudo mime inbox                                      # the question, as JSON
ssh "$MD_HOST" "sudo mime send answer --to ID <<<'{\"text\": \"Merge them.\"}'"
```

You can also answer in the [web app](web-app.md#answering-a-question).

The answer is the agent's next prompt, in the same session, and it carries on. Whatever else
reaches its inbox while it works is delivered the same way, when its turn ends.
`CLAUDE_VM_TURNS` caps the turns (20 by default).

`ssh "$MD_HOST" sudo mime log --from ID` shows every message the agent sent, accepted or refused, with
the reason. The bus refuses a type no channel carries, a recipient there's no channel to, and a body
that doesn't match its schema; the agent sees the reason and can fix the message.

## Seeing what it did

```bash
ssh "$MD_HOST" journalctl -u barre -o cat | grep ID       # each lookup and connection, allowed or refused, with the reason
ssh "$MD_HOST" sudo jete exec ID -- ls -la /home/agent    # what it left behind
```

A refused connection looks to Claude Code like a network error: a name that doesn't resolve, or a
connection closed before TLS completes. The reason is only in barre's log. So when a task fails
for no clear reason, check the log for refusals, and allow what it legitimately needs.

## Cleaning up

VMs stay running until removed:

```bash
ssh "$MD_HOST" sudo jete ls
ssh "$MD_HOST" sudo barre-vm rm ID      # removes its policy, detaches it from mime, then removes the VM
```

## Limits, for now

- **Memory.** VMs get jete's default, 512 MiB, which is enough for short prompts. `barre-vm` has no
  way to ask for more yet.
- **Started by hand.** No tickets and no control plane: those come later in the
  [build order](../build-order.md). `claude-vm` is the runner until then, and waits in the
  foreground while the agent waits for an answer.
- **Subscription terms.** Your own agents, on your own machines, for your own work. Before VMs run
  work for anyone else, this moves to an API key added by barre.
