# Repo access — design

How an agent works on its instance's repos: it uses `git` and `gh` like a developer on the team,
as an identity the host chooses, with limits enforced by GitHub, barre and the host rather than by
its instructions. Step 4 of the [build order](../build-order.md). Which repos, and which roles, is
the instance's configuration ([instances.md](instances.md)).

## Scope

**Does**

- Give an agent a clone of a repo its role may work on, with push access to branches.
- Let it open pull requests and comment on them.
- Make what it pushes attributable: to its role by GitHub, to its µVM and ticket by the commit
  author.

**Does not**

- Wrap git in a tool of our own. The agent knows git; a wrapper would cost tokens and add nothing.
- Let an agent merge into `main`. Only the human does (principle 8).
- Teach barre about git or GitHub's API. barre allows names and ports, and sets the header it's
  given on requests to the names that carry a credential; it doesn't know what they mean.

## Trust model

Git's own: everyone with write access is trusted to push branches and open pull requests, and the
guardrail is the merge into `main`. An agent is trusted like a developer on the team, and no more.

| Limit | Enforced by |
|---|---|
| Which repos | The GitHub App is installed on the instance's repos only. The host narrows each token further, to the one repo the task is on. |
| What it may do there | The App's permissions: contents and pull requests, read and write. No administration and no `workflows`, so GitHub refuses a push that changes `.github/workflows/`, and the agent can't add CI that runs with the repo's secrets. |
| No merging into `main` | A ruleset on `main` that restricts updates to its bypass list, which is the human alone (as repository admin, for pull requests): nobody else can push to `main` or merge into it, whatever a pull request's approvals. Also: changes arrive only by pull request, with a code owner's approval, and the human is the only code owner. |
| No releases | A tag ruleset on `v*` that restricts creating, moving and deleting those tags to the human alone (as repository admin). A pushed `v*` tag is what starts the release workflow, so an agent can't release, or move a release to other commits. The workflow's own token can publish, but it exists only inside a run your tag started. |
| Where it can reach | barre: the role's `allow` rules in the instance include `github.com` and `api.github.com`. |
| Who pushed | The token. The host mints it for the µVM's role; the agent doesn't choose it and holds no other. |
| Which µVM wrote a commit | The commit author, set by the host (see [Identity](#identity)). |

An identity can push to any unprotected branch, including another agent's. That's how git works on
a team too, and it's left to review: the human sees every commit before a merge, and each commit
names its ticket. When agents run at the same time, a regisseur rule can flag a pull request whose
branch has commits from another ticket.

## Identity

- **One GitHub App per role.** Each App is its own bot user (`example-worker[bot]`), with its own
  permissions: a worker opens pull requests, a planner might only comment. Step 4 needs one role,
  `worker`.
- **Not one per µVM.** GitHub identities are permanent and µVMs are thrown away after each task.
  Within a role, the commit author tells µVMs apart.
- **The author is set by the host, not asked of the agent.** The environment the agent starts in
  sets `GIT_AUTHOR_NAME`, `GIT_AUTHOR_EMAIL`, `GIT_COMMITTER_NAME` and `GIT_COMMITTER_EMAIL`, for
  example `worker (µVM 39195192)` with the App's bot email. The agent could override them, but only
  deliberately, and review would see it.
- **Not machine users.** GitHub's terms allow one free machine account per person; Apps scale to
  several roles, and their tokens are short-lived.
- **Not fine-grained personal tokens.** They can be scoped like an App, but they act as the person
  who made them: the agent's pull requests would be the human's own, which the human can't approve,
  so the review rule couldn't hold. They also live up to a year and can't be narrowed per task.

### Creating a role's App

`scripts/create-github-app NAME [--org ORG]`, on the Mac. GitHub has no API to create an App
outright, so the script uses GitHub's manifest flow: it opens GitHub's page with the App described
(contents and pull requests, read and write; no webhook; installable only by its owner), the human
clicks Create, and GitHub hands the App's id and private key back to the script. It saves them under
`~/.config/machinesdancing/github-apps/<slug>/`, readable only by the human, and opens the page to
install the App on the repos its role works on. The key then goes to the host's credentials
directory ([instances.md](instances.md#credentials)).

## How a task gets access

Today `scripts/claude-vm` does this, from the Mac, over ssh ([claude-code.md](../guides/claude-code.md#working-on-a-repo));
later regisseur does, on the host.

1. It reads the instance: the role, its App, its barre rules, the repo.
2. It starts the µVM with the role's barre rules.
3. It mints an installation token for the role's App, narrowed to the task's repo, from the App's
   private key in `/etc/machinesdancing/credentials/` (the key never leaves the host):
   `sudo github-token APP OWNER/REPO`, installed by the `credentials` Ansible role, prints it.
4. It gives the token to barre, not to the µVM ([barre.md](barre.md#g2-credentials)): as
   `Authorization: Basic` (`x-access-token` and the token) for git on `github.com`, and
   `Authorization: Bearer` for the API on `api.github.com`, with `barre credential`, over stdin:
   never on a command line. The role's rules name them, `github.com@github-git` and
   `api.github.com@github-api`, and barre sets them on every request to those names.
5. The agent clones, branches, commits, pushes and opens its pull request with `git` and `gh`, which
   hold placeholders: git through a credential helper in the guest image, `gh` through a small
   wrapper that sets `GH_TOKEN`.

GitHub fixes an installation token's life at one hour, and it can't be extended; a new one can be
minted at any time. So, for a task longer than that, the host gives barre a fresh token every 50
minutes, the same way; barre reads it on each request, and the agent notices nothing.

## Known limits

- **The agent can use the token it can't hold.** Through barre, toward `github.com` and
  `api.github.com`, as far as the token's scope allows: one repo, contents and pull requests, an
  hour at a time. The merge rule is what keeps that from reaching `main`.
- **Agents in one role share an identity.** GitHub can't tell whether worker A pushed to ticket B's
  branch; only the commit author says so, and the agent can change it. Review covers this for now.

## Later: signed commits

If review isn't enough once agents run at the same time, commits can be signed by the host:

- Git signs each commit itself, through the signing program it's configured with
  (`gpg.ssh.program`): a small helper in the guest image. The agent isn't asked, and no MCP tool is involved.
- The helper asks a signer on the host over vsock, on mime's port. The host knows which µVM is
  asking and signs with that µVM's key, which never enters the µVM. (jete-agent's channel only
  runs from the host into the guest, so it isn't the place.)
- GitHub won't show these commits as verified, since an App can't register keys. The check is a
  regisseur rule: each commit on a ticket's branch is signed by that ticket's µVM.

### Why restricting updates, not only reviews

The App needs pull-request write to open pull requests, and that permission also lets it approve
and merge them; GitHub can't grant one without the others. Code-owner review alone doesn't stop
it: GitHub doesn't ask a pull request's author for their own review, so on a pull request the human
opened, the only code owner's review isn't required, and the agent's approval was enough to make it
mergeable. With the agent able to push to the branch behind it, approve and merge, its code could
reach `main` unreviewed. Restricting updates to the human closes that: merging is the human's act,
not a consequence of approvals (principle 8).

## Milestone

**Done when** a ticket on the instance's repo, started by hand, ends in a pull request opened by the
worker App, with commits authored by its µVM, which the human reviews and merges; and, from inside
that µVM, pushing to `main` and pushing a change under `.github/workflows/` are refused by GitHub,
and the agent's approval leaves a pull request blocked.

**Done** (23 November 2026):

- The first ticket, a "Try it" section for the README, became #29: opened by
  `machinesdancing-worker[bot]`, its commit authored by `worker (µVM 64814eab)`, reviewed and
  merged by the human. barre's log shows the µVM reached `api.anthropic.com`, `github.com` and
  `api.github.com`, and nothing else.
- From a µVM holding the App's token: a push to `main` was declined ("Changes must be made through
  a pull request"); a branch adding `.github/workflows/check.yml` was refused ("without `workflows`
  permission"); the agent's approval of a test pull request (#31) first made it mergeable, which
  led to restricting updates, after which it showed blocked. The agent trying the merge itself
  wasn't run: it's a merge into `main`, left to the human.
