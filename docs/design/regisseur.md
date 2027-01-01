# regisseur — design

regisseur is the control plane. It turns a queued ticket into an agent, runs the work through its
states, and removes the agent when the work is merged or stopped. It does all of this through the
other tools' interfaces: jete, barre, mime, GitHub. Step 7 of the [build order](../build-order.md).
Its place in the whole is in [architecture.md](../architecture.md#how-a-ticket-becomes-an-agent).

In a ballet company, the régisseur runs the performances, keeps the repertoire and calls the cues,
so each show runs as set.

This is a starting design, for review before any code.

## Scope

**Does**

- Read the instance, and the tickets in its work repo.
- Spawn an agent for a queued ticket. That means booting its µVM with its role's egress rules,
  giving barre its credentials, attaching it to mime, preparing its workspace, and sending it its
  `task`.
- Run the agents' sessions through the runner, and keep them within a budget.
- Move the ticket through its states, on events from the bus, GitHub and the runner, and commit
  each change to the work repo.
- Run the instance's rules: event in, deterministic action out.
- Remove the agent, with its access, when its work is done, cancelled or blocked and cleared.
- Say what it's doing, on a control socket: the tickets, their agents, and its events as they
  happen.

**Does not**

- Do judgment. When a step needs a decision, it sends a message to an agent or the human.
- Merge. Only the human merges (principle 8).
- Check messages on their way. That's mime's job. regisseur is an endpoint on the bus (`system`),
  like an agent or the human.
- Know how a VM, a connection or a message works inside. It runs `barre-vm`, `barre`, `mime`,
  `github-token` and `jete exec`, as `claude-vm` does today.

## Decisions

| Topic | Decision |
|---|---|
| Packaging | Its own crate and binary, `regisseur`, run as a systemd service on the host. Not part of jete: jete's daemon (`jete serve`) knows nothing of regisseur, and jete must never depend on it. |
| Privilege | Its own user. A sudoers file (from Ansible) lets it run exactly the commands it needs as root, and nothing else. See [Running it](#running-it). |
| Workflow engine | Our own, small, as a reconcile loop. Not Temporal or another engine. See [Why not a workflow engine](#why-not-a-workflow-engine). |
| Lifecycle | A workflow: stages, each a role doing something, with a condition for when it's finished. Step 7 has one workflow, built in, the [lifecycle](#the-lifecycle) below. Workflows the instance declares come with the second role ([Later](#later-and-how-it-fits)). |
| Rules | The instance's rules are only the reactions beyond the lifecycle. Each one binds an event to a built-in action. |
| Events | GitHub and the work repo are polled every minute, GitHub with conditional requests. The bus is pushed: `mime wait --for system` returns as a message arrives. No webhooks, since the host isn't reachable from outside. Correctness rests on the loop, not on events. See [Why a reconcile loop](#why-a-reconcile-loop). |
| Tickets | One Markdown file per ticket in the work repo, with YAML front matter. regisseur commits each state change itself. |
| Agents per ticket | Any number, one per role. Step 7 spawns one, the worker, but nothing assumes there's only one: a reviewer joins the same ticket later. |
| What a role delivers | Each role says how its work is finished: `delivers = "pull-request"` for a worker. It's the only kind at step 7, and the lifecycle's pull request rows apply to it alone. Others come with their roles ([Later](#later-and-how-it-fits)). |
| Its interface | A control socket, `/run/regisseur/<instance>/control.sock`, with mime's protocol: one JSON request line, one JSON response line. `regisseur ls` and the web app (step 8) are its clients. See [Watching it](#watching-it). |
| The runner | Part of regisseur, not a tool of its own: a module that knows a VM, a harness adapter and an inbox, and nothing about tickets or rules. The Claude Code adapter is `harnesses/claude-code.toml`. See [The runner](#the-runner). |
| Its identity on GitHub | A GitHub App of its own (`<instance>-regisseur`). See [Its GitHub App](#its-github-app). |
| The instance on the host | regisseur keeps a clone of the instance repo and reads `main` after each fetch. A change takes effect once the human merges it. |

### Why a reconcile loop

regisseur doesn't record "what to do next". It holds two things:

- **What should be:** the tickets in the work repo, each in a state.
- **What is:** the VMs running, the runners, the pull requests on GitHub, the messages to `system`.

Every pass compares the two and takes the step that closes the gap. A queued ticket with no agent
gets one. A ticket in *review* whose pull request has merged moves to *done*, and its VM is
removed. Each step is safe to repeat, so a restart, a crash or a missed event costs at most a
repeated check, never lost or doubled work. The loop runs after every event, and once a minute
anyway.

So events are only a way to run the loop sooner. Polling misses nothing: a merge seen a minute
late is still seen, and a pass after a restart catches up on everything. Webhooks alone would
need this anyway, since GitHub doesn't guarantee their delivery and the host isn't always up. If a
minute ever matters, webhooks can be added as a signal to run the loop now, with polling kept as
the safety net, the way Kubernetes controllers watch and resync.

The few facts that aren't in git or on GitHub are kept in `/var/lib/regisseur/<instance>/agents/<vm>.json`:
the agent's ticket, role and repo, its session, the last message id it was given, and what it has
spent.

### Why not a workflow engine

Architecture open question 7 left Temporal to this step. The recommendation is our own loop, for
now:

- **The state is already durable.** Ticket state must live in the work repo (principle 9), and
  agent state lives in jete, mime and GitHub. An engine would hold a second copy of where each
  ticket has got to, which can disagree with the first.
- **The steps are ours either way.** They're calls into jete, barre, mime and GitHub, and the
  conditions for a stage being finished are our events: a message type, a merge, an approval. An
  engine adds ordering, retries and waiting, which the loop already has, because a stage is just
  state and every step is safe to repeat.
- **The scale is small.** A few agents, stages that take hours or days.

| Kind | Examples | Why not, for now |
|---|---|---|
| Durable execution | Temporal, Restate, Inngest, Hatchet | Workflows are code, not configuration; each keeps its own state and is a server to run. Temporal's Rust SDK isn't stable. Restate is the lightest, with a Rust SDK: the first to look at if we need one. |
| Business process (BPMN) | Camunda, Zeebe | Made for approval chains, which fits in spirit; heavy (a JVM, a database), and the format is far more than a list of stages. |
| Data pipelines | Airflow, Dagster, Prefect, Argo | Scheduled task graphs, in Python or on Kubernetes. Our stages wait days for a human and react to messages. |
| Automation | n8n, Windmill, GitHub Actions | Glue for webhooks and APIs. GitHub Actions would also run where we've chosen to have no CI with secrets. |

Stages that run in parallel and join aren't a reason for an engine: each pass starts every stage
whose `after` stages are done, as make or a Kubernetes controller does. What would be: steps that
must be undone when a later one fails (rolling back a deploy), or many long timers, or many
workflows at once. Then Restate, then Temporal. Workflows are declared as data, so they could be
translated to an engine then.

The engine isn't a machinesdancing tool of its own either: running the lifecycle is regisseur's
job. It's a module, with a boundary, like the runner.

## Tickets

The work repo is the instance's: a private repo, one file per ticket, so parallel changes don't
conflict.

```markdown
---
title: "README: mention mime"
repo: OWNER/REPO             # optional: the role's only repo
role: worker                 # optional: the instance's only role that delivers a pull request
state: queued
---

The README doesn't mention mime, the message bus, which now exists (docs/design/mime.md). Add it.
Ask whether it belongs with the tools that exist or with what's coming.
```

The file is `tickets/<id>.md`. The id is the file's name, in lowercase letters, digits and dashes.
regisseur adds to the front matter as the work goes on:

- `agents`: the agents working on it, by role, each with its µVM (`agents: {worker: {vm: cfb213e9}}`).
- `branch`: always `ticket/<id>`.
- `pull_request`: the pull request's URL.
- `reason`: why the ticket is blocked.

Some names are reserved for what comes later, so no ticket written now uses them for something
else: `workflow` and `stage`; `after` (tickets this one waits for); `parent` (the ticket this one
is part of); and `priority`.

`origin` isn't reserved any more: it's `<role>:<vm>`, who proposed a ticket (a `propose-ticket`,
below). Only regisseur writes it. An author can't (it isn't in `$defs/authored`), and a human's
edit of a draft keeps it.

### The schema

A ticket's shape is `crates/regisseur/types/ticket.json`, a JSON Schema (draft 2020-12) in two
parts. `$defs/authored` is what an author writes: `id` (lowercase letters, digits and dashes),
`title` (not empty), `text`, `repo?` (`OWNER/REPO`) and `role?`. The schema itself is the front
matter: the authored fields but `id` (the file's name) and `text` (the body), plus `state` (one of
[the states](#states)) and what regisseur adds (`agents`, `branch`, `pull_request`, `reason`,
`origin`),
with `additionalProperties: false`. So the reserved names, and any field it doesn't name, are
refused.

regisseur checks every ticket file against it, with the `jsonschema` crate (the version mime uses),
after parsing the YAML. A file that fails isn't run: it gets a `ticket.invalid` event and shows as
`invalid` in `ls`, with the schema's reason, as the field and what's wrong (`state: "started" is
not one of ["draft", ...]`, `repo: "nope" does not match ...`). What a schema can't say, regisseur
checks in code: the branch is always `ticket/<id>`, and the instance has the repo and the role.

It commits each change to `main` with its own App, one commit per change, rebasing and retrying if
the human pushed in between.

Why YAML, when the instance is TOML: tickets are read on GitHub, which shows YAML front matter as
a table above the text, and TOML front matter as plain text run into one paragraph. It costs a
second parser in regisseur, which is a new dependency, as is the `toml` crate for the instance.
`serde_yaml` is no longer maintained, so it's a maintained YAML crate, chosen when it's built. The
fields are plain strings and lists, so YAML's surprises don't come into play: regisseur checks
each field's type and leaves a ticket that doesn't match alone, saying why in `regisseur ls`.

### States

```mermaid
stateDiagram-v2
    [*] --> draft
    draft --> queued: human
    [*] --> queued: human
    queued --> in_flight: spawned
    in_flight --> review: ready-for-review, checked
    review --> in_flight: changes requested
    review --> done: merged
    in_flight --> blocked: budget, failure, VM gone
    review --> blocked: budget, failure, VM gone
    blocked --> queued: human
    queued --> cancelled: human
    in_flight --> cancelled: human
    review --> cancelled: human, or PR closed
    blocked --> cancelled: human
    done --> [*]
    cancelled --> [*]
```

| State | Means | Set by |
|---|---|---|
| `draft` | Written, not to start yet. | The human |
| `queued` | To start, when there's a free slot. | The human |
| `in-flight` | An agent is working on it. | regisseur |
| `review` | Its pull request is open, and the agent waits for review. | regisseur |
| `done` | Its pull request was merged. The agent is gone. | regisseur |
| `blocked` | Stopped, with a `reason`. The VM is kept, so the human can look. | regisseur |
| `cancelled` | Stopped for good. The agent is gone. | The human, or regisseur when the pull request is closed unmerged |

The human writes only `draft`, `queued` and `cancelled`. Setting a blocked ticket back to `queued`
starts a fresh agent on the same branch, if the branch was pushed. regisseur refuses other changes
the human makes to `state`: it reverts them and says why in the commit.

## The lifecycle

The one workflow at step 7, built in and the same for every instance (principle 13). It's the
default workflow later, when instances declare others. The ticket's role is the one that
spawns first. At step 7 it's a worker, which delivers a pull request, so the rows below about
`ready-for-review` and the pull request apply to it.

| Event | What regisseur does |
|---|---|
| A ticket is `queued`, and there's a slot | **Spawn.** `barre-vm run` with the role's rules. Credentials for barre: `claude`, and the role's GitHub App token for the ticket's repo, renewed every 50 minutes. `mime attach` with the role's channels. In the VM, as `agent`: clone the repo and check out `ticket/<id>`, new or from the remote. Send `task` from `system`, with the ticket. Start the runner. Commit `in-flight`. |
| The agent sends `ready-for-review` to `system` | **Check.** There's an open pull request from `ticket/<id>`, opened by the role's App, and the branch head on GitHub is the commit the agent names. If so, commit `review` with `pull_request`. If not, send the agent `not-ready`, with the reason. When the head is the only thing wrong, GitHub may not show the push yet: ask again, bypassing the ETag cache, up to five looks about 2.5 s apart (ten seconds), and refuse only if the head is still another commit. The wait doesn't hold up the pass: a timer wakes the loop for each look. The other reasons are refused at once. |
| The agent's turn ends with nothing waiting, no open question, and no `ready-for-review` | **Nudge once.** Send `not-ready`: "you ended your turn without asking or sending ready-for-review". If it happens again, **block** the ticket. |
| A pull request from `ticket/<id>` is merged | **Done.** Commit `done`. Remove the agent. |
| A pull request from `ticket/<id>` is closed unmerged | **Cancel.** Commit `cancelled`. Remove the agent. |
| The human sets `cancelled` | Remove the agent. |
| The budget runs out, a turn fails twice, or the VM is gone | **Block.** Stop the runner. Commit `blocked`, with the reason. |

When a ticket is done or cancelled, every agent on it is removed, whatever its role.

**Remove the agent** means: stop its runner, `barre-vm rm` (which revokes its policy and
credentials and detaches it from mime), and forget its state file. Its messages stay in mime's
record, and its branch stays on GitHub.

Where architecture's example had a rule open the pull request on `ready-for-review`, the agent
opens it here, with `gh`, as it does today, since its title and description are judgment.
regisseur checks it instead of trusting the message.

### The wait for the human

An agent that sent an **ask** waits on the human ([mime.md](mime.md#asks)). regisseur keeps it in
the agent's record as `waiting`: the message's id and its type (`question` or `ready-for-review`).
It's a field of its own, apart from the agent's status (a parked agent can wait on the human) and
from `asked`, which the runner's nudges and the `no-progress` check read, unchanged.

- **Set** when a turn ends having sent a `question`, and when regisseur accepts a `ready-for-review`
  and moves the ticket to `review` (not on a refused one, nor one answered with `not-ready`). A
  second `ready-for-review` sets it again.
- **Cleared** when the answer starts a turn (`why: answer`), when the `review` is delivered
  (`review`), when a `conflict` is sent (`conflict`), and with the agent when it's removed
  (`removed`). A clean merge of main (`branch.updated`) and a note leave it.

Each is an event, `wait.started` and `wait.ended`, with `ticket`, `vm`, `message`, `type` and, for
`ended`, `why`. `/api/tickets` gives each agent `waiting_for_human: {message, type}` or `null`, and,
for a question only, the older `waiting_for_answer`.

### The checks are replies, not refusals

`ready-for-review` goes to `system`, which is regisseur itself. A failed check is regisseur, as the
recipient, answering `not-ready`. mime has already accepted and recorded the message, which is
right: the agent did send it. Refusing in mime, before delivery (architecture's *before* rules), is
for messages between other parties, where the recipient shouldn't see a bad message at all. No
step 7 rule needs that, so mime doesn't change.

## Rules

Everything beyond the lifecycle is a rule in the instance. A rule binds an event to a built-in
action. Rules are only added: none can turn the lifecycle off.

```toml
[[regisseur.rules]]
on = "main.updated"                 # a product repo's main moved
do = "update-branches"              # tickets in review: main merged into their branch; on a conflict, `conflict` to the agent

[[regisseur.rules]]
on = "review.submitted"             # a review by someone other than the role's App
do = "send-review"                  # `review` to the agent, with the review's URL; the ticket goes back to in-flight
```

The two step 7 rules:

- **`update-branches`.** When a product repo's `main` has a commit a ticket in review doesn't,
  regisseur merges it into the branch in the agent's own clone, through `jete exec`, as the
  agent's commit author, and pushes: a deterministic step in the agent's workspace, while no turn
  runs. Not GitHub's update-branch: that would need the role's App token, which regisseur never
  holds (barre does, for the VM). If the merge conflicts, it's undone, the agent gets a
  `conflict` message naming the pull request, `main`'s commit and the files, and the ticket goes
  back to `in-flight`. The agent merges `main` itself, pushes, and sends `ready-for-review` again.
- **`send-review`.** A review by anyone but the role's App, asking for changes or commenting,
  sends the agent a `review` message with its URL, and the ticket goes back to `in-flight`.
  Approvals send nothing. The agent reads the review with `gh`, pushes, and sends
  `ready-for-review` again, which is checked as the first one was.

Each needs its channel, from `system` to the role, carrying `review` or `conflict`: regisseur
checks, when it loads the instance, that every rule it turns on has one.

A third, built with the lead ([lead.md](lead.md#built-l3-part-2-the-lead-in-regisseur)):

```toml
[[regisseur.rules]]
on = "ticket.state"                 # a ticket with an `origin` was queued, reached review, was done, blocked, cancelled, or a draft discarded
do = "notify-proposer"              # `progress` from `system` to the proposing VM, if it's still running
```

- **`notify-proposer`.** A sentence saying what happened, with the ticket's file URL and its pull
  request in `refs`. Its channel is `system → <role>: progress`, for each role that may propose.

Events, to start: `ticket.<state>`, `main.updated`, `review.submitted`, `pr.merged`, `pr.closed`,
`message.<type>` (to `system`), `turn.ended`. Actions, to start: `update-branches`, `send-review`,
`comment` (on the ticket's pull request). More come as rules need them.

## Messages

regisseur sends and reads a few types. Their shapes are regisseur's, because its code depends on
them, so their schemas are in this repo (`crates/regisseur/types/`). An instance names them in its
channels, but can't redefine them.

| Type | From → to | Body |
|---|---|---|
| `task` | system → role | `ticket`, `title`, `text`, `repo`, `branch`, `workspace`: the ticket, as written, and where its clone is in the VM |
| `ready-for-review` | role → system | `pull_request`, `head`: the commit, `summary` |
| `not-ready` | system → role | `reason` |
| `review` | system → role | `pull_request`, `review`: its URL, `state`: `changes-requested` or `commented`, `by`: who |
| `conflict` | system → role | `pull_request`, `main`: the commit that conflicts, `files` |
| `note` | human → role | `text` (up to 16 KiB), `refs` (URLs); see [lead.md](lead.md#part-2-saying-something-to-an-agent) |
| `reply` | role → human | `text`, `refs`, `note`: the id of the note it answers |
| `propose-ticket` | role → system | `id`, `title`, `text`, `repo?`, `role?`: exactly `$defs/authored`, nothing else; see [lead.md](lead.md#built-l3-part-1-an-agent-proposes-a-ticket) |
| `proposed` | system → role | `ticket`, `outcome`: `draft` or `refused`, `reason` when refused; `refs` has the ticket file's URL when written |

The instance declares the channels, as now. When it loads, regisseur checks that every channel its
lifecycle and rules need is declared. If one is missing, it stops with a message naming the
channel. Nothing is added silently (principle 4).

```toml
[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready", "review", "conflict"]

[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review", "progress"]
```

Questions and answers stay between the agent and the human, as in B1.

## Ticket rooms

With `[[mime.rooms]]` in the instance, regisseur makes a room for each ticket and decides who is
in it; mime holds it and enforces the rights ([rooms.md](rooms.md), [mime.md](mime.md#rooms)).
An instance with no template makes no `mime room` call at all.

- **Templates.** `for` (roles) and `members` (`who`: `agent`, `human`, `proposer` or a role's
  name; `post`, `read`, `wake`). They load with the instance and `instance` shows them as loaded
  (`rooms`). Loading, and `regisseur check`, refuse: a type that's neither regisseur's nor the
  instance's, a `who` that is no role and none of the three words, a role in two templates'
  `for`, a `for` that isn't a role, `system` as a member, a `who` named twice in one template.
- **Membership.** When a ticket whose role has a template gets its first agent, regisseur creates
  `ticket:<id>` and joins: the ticket's agents (`role:vm`, while active or parked; a blocked agent
  is stopped and leaves), `human`, the proposer (the ticket's `origin`, only while that agent is
  active and its VM alive) and every active agent of a named role. When the ticket is done or
  cancelled, the room is closed.
- **Reconciled.** Each pass compares `mime room ls` with what the templates and the agents say,
  then creates, joins (with the rights, replacing what differs), leaves and closes to match, so a
  restart of regisseur or mime heals on the next pass. Calls go to the home host's mime. A failed
  call is an `error` event and is tried again next pass; it never stops the pass. The sudoers file
  gives regisseur `mime room --instance NAME *`.
- **The contract** names the agent's room and what it may post there, or that it only reads; the
  sentences for `question`, `note` and `propose-review` say "in your room" when they go there
  instead of to a channel to `human`.
- **Waking.** A room copy carries `wake`. The runner starts a turn only for a message that wakes:
  a direct message (it has no `wake`) or a room copy with `wake: true`; `proposed` still doesn't.
  A copy with `wake: false` waits in the agent's `pending`, in order with the rest, and is not
  acknowledged to mime until a turn takes it (acknowledging is cumulative, so regisseur
  acknowledges only up to the message before the first one held). A turn started by a waking
  message takes every pending message.
- **Asks in rooms.** A `question` (any `wait_after` type) the agent posts to a room is an open
  question of the agent (`asks` in its state, oldest first) and sets its wait on the human, as
  one to `human` does; `waiting_for_human` and `waiting_for_answer` in `ls`/`show` point at the
  oldest open one. The human's `answer` in the room closes the question it names with `re`, or the
  only open one when it has no `re`, as soon as regisseur reads it, whether or not it wakes the
  agent. With two or more open and no `re`, it closes none: the agent gets it (if it wakes) and
  goes on waiting. An answer whose `re` is not one of this agent's open questions (another
  agent's) closes none. While a room question is open, a turn started by anything else (a waking
  post) doesn't end the wait, and isn't nudged for asking nothing. An agent with no open room
  question behaves as before: a started turn that isn't a turn of notes ends its wait.

## Watching it

regisseur listens on `/run/regisseur/<instance>/control.sock`, owned by `regisseur`, mode 0600, so only it
and root can use it. The protocol is mime's: one JSON request line per connection, one JSON
response line, `{"ok": true, ...}` or `{"ok": false, "error": ...}`.

| Op | Gives |
|---|---|
| `ls` | The tickets not finished, each with its state, agents, turns and spend, and any question waiting for the human. With `"finished": N`, also the N most recently finished (done or cancelled), newest first, after the others: state, title, pull request, `finished` (when), `turns` and `tokens` |
| `show` | One ticket: its front matter, its agents, its pull request, its last events |
| `stop` | Stops a ticket's agents and sets it `cancelled`, as the human. The same as committing `cancelled`. It commits "stopped by the human, with regisseur stop"; on the viewer socket, which is the web app's, "stopped by the human, from the web app", and its `ticket.state` event carries `"via": "viewer"` |
| `instance` | The configuration regisseur runs, read-only, from what it loaded when it last read the instance (no file is read per request): `name`, `repo` (the instance repo's URL), `commit` (`short` and `full`: the checkout's commit it loaded) and `loaded_at`; `work` (normalized), `max_agents`, `rules` (`event`, `action`); `roles`, each with `github_app` (the name), `delivers`, `repos` (`repo` and `access`: `write` for a role that delivers a pull request, `read` for one that delivers messages), `allow` (each rule as written, and as `name`, `ports` and `credential`, the credential's name), `budget`, `parking` (seconds, when set), `drafts`, `skills` (names), `instructions` (the role's text from the instance, or the lifecycle's default, with its placeholders unfilled: not regisseur's preamble) and `instructions_file` (its path in the instance repo); `channels` (`from`, `to`, `types`); `types` (the instance's own); and `warnings` (what `regisseur check` warns about). It names credentials and holds none, and has no host path. Before the first load, `{"ok": false}` |
| `follow` | Events as they happen, one JSON line each, until the client goes: state changes, turns starting and ending, budget, checks failed. With `after`, from there in the record |
| `events` | The event record after an id (`after`), oldest first, at most `limit` (1,000 by default, 10,000 at most) |

Every event is kept, in `/var/lib/regisseur/<instance>/events/<date>.jsonl`, append-only, one JSON line
each, with an `id` (a ULID, so ids sort in time) and a version `v`: states changing, agents
spawned and removed, turns started and ended (with how long, the tokens, and the harness's own
usage), checks, reviews, conflicts, errors. It's what git doesn't hold, and what the web app's
dashboard is made from. `follow` with `after` streams the record from there, then each event
as it happens; without `after`, from now. A client that falls behind is caught up from the record.

What the dashboard needs of an event, all additions to `v: 1` (the fields before are unchanged):

- `ticket.seen` (`ticket`, `state`): regisseur's first sight of a ticket, when it sets `first_seen`.
  Where cycle time starts. Tickets known before this was written have none.
- `agent.spawned` has `budget`: `{turns, tokens, turn_minutes}`, the role's limits.
- `agent.blocked` and a `ticket.state` into `blocked` have `kind`: `budget-turns`, `budget-tokens`,
  `turn-timeout`, `turn-failed` (two turns in a row failed), `no-progress` (two turns ended with no
  question and no ready-for-review), `vm-gone`, `spawn-failed` (no VM, no credential, no role, or
  the setup failed), `other`.
- `not-ready` has `kind`: `check` (the check of a ready-for-review failed) or `nudge` (a turn ended
  with no question and no ready-for-review; the event is new, written as the message is sent).
- `turn.started` has `for`: the types of the messages the turn was started on, in order, without
  repeats (`["task"]`, `["review"]`, `["answer", "note"]`), and `note`: true when all were notes.
  Events from before `for` have none.
- `turn.ended` has `tokens_in`, `tokens_out`, `tokens_cache_write` and `tokens_cache_read`, read
  through the harness adapter's pointers of the same names, and left out when the harness doesn't
  give one. `tokens` stays the budget's sum.
- Every `ticket.state` has `why` and `by`. regisseur's own: `by: "regisseur"` (`stop`, which the
  human asks for, has `by: "human"`). The human's edits of the file: `by: "human"` and a `why` of
  "the human set it to STATE", with ", in the work repo's commit SHA" if the commit is found.

`regisseur serve --viewer-group GROUP` also listens on `/run/regisseur/<instance>/viewer.sock`, mode 0660,
for that group: `ls`, `show`, `types`, `instance`, `follow`, `events`, `stop`, and the three that write tickets, and
nothing else ([web-app.md](web-app.md)). `ls` says, beside the tickets, the slots (`max_agents`, in use; and each host's, `max_vms`, when jete reports them: `slots.hosts`, see
[Hosts](#hosts)) and the queue in its order, and each agent's budget next to its spend. Each agent carries
`host`, the name of the host its VM is on.

The three that write tickets are the viewer socket's alone: the control socket refuses them.
Each is one commit to the work repo's `main`, made with regisseur's App after the request is
checked, and records a `ticket.state` event with `by: "human"` and `via: "viewer"` (`write` of a
new ticket also records `ticket.seen`). If the human pushed in between, regisseur starts again from
what they pushed, so a refusal is about the ticket as it is then, and gives up after three tries.

| Op | What it does |
|---|---|
| `write` | `{op: "write", id, title, text, repo?, role?, state}`: writes `tickets/<id>.md`. The request is checked against `$defs/authored` (nothing else is taken) and `state` is `draft` or `queued`. Refused: an id already in `tickets/`, unless that ticket is a `draft` (then it is an edit, and the state stays `draft` or becomes `queued`); an id the event record has seen, even if the file is gone; a repo or role the instance doesn't have, or a role that doesn't deliver a pull request; a text over 64 KiB. The commit says "written by the human, from the web app", or "edited by the human, from the web app". |
| `queue` | `{op: "queue", ticket}`: a `draft` becomes `queued`, as if the human had committed it. |
| `discard` | `{op: "discard", ticket}`: a `draft` is deleted, in a commit that says it was discarded from the web app. The event is `ticket.discarded`; the id isn't used again. |

`queue` and `discard` refuse a ticket that isn't a `draft`.

For the web app's form, `ls` and `show` give each ticket's `repo` and `role` (null when it names
none) and a draft's `text`, and `ls` gives `choices`: `{roles: [{role, repos}]}`, the roles that
deliver a pull request and the repos each works on.

A finished ticket has no agents left, so what `ls` says of one with `finished` comes from the event
record: it finished when its last `ticket.state` event to `done` or `cancelled` was recorded (not
said if the record never saw it), and its turns and tokens are summed from its `turn.ended`
events. `regisseur ls --finished N` is the same on the command line. Without `finished`, `ls`
answers as before.

`sudo regisseur ls` and the others are clients of it, as `mime ls` is of mime's socket. Until the
web app (step 8), they're how the human sees what's going on. The web app's backend will be a
client too, so the API it needs exists from R1, and is used from the start. How that backend gets
access, and how it sends as `human`, is the web app's design: [web-app.md](web-app.md).

## The runner

The runner is what `claude-vm`'s turn loop does now, as a module of regisseur. For one agent, it:

- starts a session with the agent's first messages (its `task`);
- when a turn ends, reads the agent's inbox, and continues the session with what's there;
- when nothing is there, waits (`mime wait --for ID`) for as long as needed, whether or not a
  question is open, since an agent in *review* waits for its review;
- enforces the budget, and tells regisseur each turn's outcome.

What differs between agent programs is in the harness adapter, a file in this repo
([architecture.md](../architecture.md#harnesses-plug-and-play)):

```toml
# harnesses/claude-code.toml
user = "agent"
start = ["claude", "-p", "--dangerously-skip-permissions", "--output-format", "json", "{prompt}"]
continue = ["claude", "-p", "--dangerously-skip-permissions", "--output-format", "json", "--resume", "{session}", "{prompt}"]
session = "/session_id"          # JSON pointers into the output
result = "/result"
failed = "/is_error"
usage = "/usage"

[env]
CLAUDE_CODE_OAUTH_TOKEN = "sk-ant-oat01-placeholder-barre-sets-the-real-one"
NODE_EXTRA_CA_CERTS = "/usr/local/share/ca-certificates/barre.crt"
CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC = "1"
DISABLE_AUTOUPDATER = "1"

[credentials]
claude = "api.anthropic.com"
```

A role names its harness in the instance: `harness = "claude-code"`, which is the default.

Each turn runs in a `jete exec` session that regisseur holds. If regisseur restarts, the session
ends, and jete-agent kills the turn. On start, regisseur continues every agent whose turn was cut
short, in the same session: "your last turn was interrupted; carry on". Restarts should be rare: an
upgrade of regisseur itself, not of mime or barre.

`claude-vm` stays as the way to run an agent by hand, without regisseur.

### Why not a tool of its own

Architecture had the runner as a separate tool. Nothing needs it on its own: `claude-vm` already
runs an agent by hand, and only regisseur starts agents otherwise. What matters is the boundary:
the runner knows nothing about tickets, and an agent program is added by an adapter file. That's a
module's boundary, and it doesn't take a separate tool to keep it.

The one thing a separate process would buy is that turns would survive a regisseur restart. That
matters while regisseur changes often, at step 7 itself, and costs a resumed turn each time. If it
proves to be a problem, the module can become its own service, one per agent, without changing what
it does.

## Proposed tickets

A role's agent may send `propose-ticket` if the instance has the channel. regisseur checks it as
it checks a `write` from the viewer socket (`author.rs`, the same code): the schema, the repo and
role, a role that delivers a pull request, an id not in use and not seen before. Then the ticket is
written as `state: draft` with `origin: "<role>:<vm>"`, in a commit made by regisseur's App
(`<id>: draft, proposed by worker:<vm> on <their ticket>`). The body can't carry `state` or any
other field: the schema refuses it, and regisseur checks again; `origin` is set from the sender
mime recorded.

**A cap on open drafts** per VM: `[roles.<role>] drafts = N`, default 3. A draft is open while its
file says `state: draft` with that `origin`; queueing or discarding it makes room. The proposal over
the cap is refused, and the refusal says so.

Either way the proposer gets `proposed`. It costs no turn of its budget: a `proposed` that arrives
alone is held by the runner until something else does (a review, a note, the agent's next prompt),
so it wakes no agent in review. An instance that lets a role send `propose-ticket` must also
carry `proposed` to it, or regisseur stops at load, as for `not-ready`.

## Budgets

Agents run without a human watching from this step on, so every agent has limits (architecture
open question 8). Per role, in the instance, with defaults:

```toml
[roles.worker.budget]
turns = 30              # turns over the ticket's life
turn_minutes = 60       # one turn longer than this is stopped
tokens = 5_000_000      # as the harness counts them: for Claude Code, input, output and cache writes
```

When a limit is reached, the runner stops the agent and the ticket is `blocked`, with the reason.
barre's log counts requests to `api.anthropic.com` per VM, which checks the count independently.

How many agents run at once is the instance's `regisseur.max_agents`: 2 to start, for the host's
memory. It counts every agent with a VM, blocked ones too, since they keep theirs. Queued tickets
wait for a slot, oldest first (architecture open question 10). With several instances on a host,
the slots are the host's, shared between them; see [Several instances](instances.md#several-instances).

## Configuration

In `instance.toml`, beside what's there:

```toml
[regisseur]
work = "https://github.com/OWNER/example-work"    # the work repo
github_app = "example-regisseur"                 # its App; tokens narrowed per repo
max_agents = 2

[roles.worker]
harness = "claude-code"
delivers = "pull-request"           # or "messages": a lead, see lead.md
# github_app, allow, budget, as before
```

A role that `delivers = "messages"` has no branch and no pull request: it waits between turns for
its next message and stays `in-flight` until the human stops it, and only one ticket of such a role
runs at a time ([lead.md](lead.md#built-l3-part-2-the-lead-in-regisseur)).

## Hosts

regisseur's own configuration (`/etc/regisseur/<instance>.toml`) may list the hosts VMs run on
([pool.md](pool.md#p1-in-detail-a-second-host)):

```toml
[[hosts]]
name = "home-box"           # no ssh: the home host, where regisseur runs

[[hosts]]
name = "other"
ssh = "regisseur@other"     # a remote host, reached over SSH
```

With a remote host, the top level of the file (before the first `[[hosts]]`) may also say how SSH is
done: `ssh_key` (regisseur's private key) and `ssh_known_hosts` (the pinned host keys). Ansible writes both
(the `pool` role); `ssh_timeout_seconds` overrides the call timeout below. `ssh_program` and `ssh_sudo` exist
for the tests.

- **No `[[hosts]]`** is one home host, named by the machine's hostname: configurations from before
  keep working. Exactly one entry has no `ssh`; none or two are refused, and so are repeated names.
- **An entry with `ssh`** is a remote host (below). The home host is listed first whatever the file's order,
  so a tie in placement goes to it. `regisseur check INSTANCE --config FILE` loads the configuration and
  says what it lists.
- **Each host** has its own `Host`: the prefix its commands run under (the home host's is `sudo -n`; a
  remote one's goes in the same place), its last `jete ls --json` (running, stopped, `max_vms`, running
  total), the VMs there that aren't this regisseur's, and whether the last look worked. mime, the
  credentials and GitHub tokens stay on the home host.
- **An agent records its host** in its state (`host`) when it is placed, and never moves. State from
  before has none, and means the home host. Every call about its VM (`barre-vm start|stop|rm`, `jete
  exec`, `mime attach`) goes to that host.
- **A remote `Host`** runs every call as `ssh -T -o BatchMode=yes -o ControlMaster=auto -o
  ControlPath=<run dir>/ssh-%n -o ControlPersist=10m <dest> /usr/bin/sudo -n <argv…>`, with
  `ConnectTimeout=10` and `ServerAliveInterval=5` x 3 added so a dead link ends in seconds, and the key and
  the pinned `known_hosts` with `StrictHostKeyChecking=yes` (no trust on first use). So `barre-vm`, `jete`
  and `mime attach --relay` run there as they run at home, under the same sudoers lines.
  - **Quoting.** ssh joins the remote argv into one line that the far side's shell reads, so each word is
    POSIX-quoted (`host::shell_quote`: plain words as they are, the rest in single quotes, `'` as `'\''`).
    The tests send spaces, quotes, `;`, `$`, a backslash, a newline, an empty word, `*` and a leading dash.
    Standard input passes through, as it does for a local call.
  - **Exit 255 is the host's, not the command's.** ssh exits 255 when it can't connect or the link dies; the
    call is an error that says "host unreachable" (`host::unreachable`), which `jete ls` at each pass turns
    into the state above. Any other exit is the command's. During a turn (`jete exec`), ssh's 255 leaves the
    agent as it is: the turn isn't counted, isn't a failure and is no step toward a limit; it is redone, as
    a turn cut short, once the host's `jete ls` answers again (asked every 10 s) and after the old turn is ended: a turn runs under a wrapper that records its pid in the VM
(`/run/agent-turn.pid`), and every redo, after a cut link or a regisseur restart, first runs one `jete exec` that
sends the recorded process group SIGTERM, then SIGKILL after 10 s, then kills every process of the harness user (tools in a group of their own), and waits until it is gone (a zombie is gone). If it can't be ended after three tries the agent is blocked, "the previous turn couldn't be ended", and no second harness runs. sshd ends a
session with no pty without hanging up its command, so nothing else stops the first harness, which must not run
beside its redo in the same workspace. The `pool` role's sshd drop-in (`ClientAliveInterval 5` x 3 for the
`regisseur` user) still frees the far side's session.
  - **The timeout.** A call that doesn't return in `CALL_TIMEOUT` (5 minutes) is given up on and the host is
    unreachable: a link that stays up while the far side doesn't answer (a dead link before the TCP timeout)
    would otherwise stall every call of a turn, and regisseur with it. 5 minutes is longer than anything
    run through a call (booting a VM takes seconds; the longest, a clone or a workspace copy, under a minute) and
    short enough not to hold a turn. The look at a host's slots gets 30 seconds, as the pass waits for it. A
    turn itself has its own limit (the budget's `turn_minutes`) and ends sooner through ssh's keepalives.
  - **Where calls go.** `barre-vm`, `jete` and `mime attach --relay` go to the agent's host. `mime send`,
    `inbox`, `wait`, `ack`, `ls`, `log` and `mime attach --host H` go to the home host's mime. Attaching a
    remote VM is two calls, the home mime's `attach --host H` with the channels and then the VM's host's
    `attach --relay`; removing it is `barre-vm rm` there (which detaches the relay) and `mime detach` at home.
  - **Credentials.** `Host::credentials` always calls `agent-credentials` on the home host, with `--to HOST`
    for a VM elsewhere: the home host mints and delivers the values over its own SSH link, and regisseur sees
    none (the [security model](../security-model.md#the-pools-ssh-identities)).
  - **The home host's name** in `[[hosts]]` and mime's `--home-host` come from one Ansible variable
    (`md_home_name`, from `md_home_host`), so `mime attach --host <home>` is always local.
- **Unreachable** is a host whose `jete ls` failed or whose ssh exited 255 or timed out. Its free slots count 0, its agents keep
  their state (nothing is ended or marked gone because their host couldn't be asked), and the next pass
  looks again. `host.unreachable` is an event once when it goes, `host.reachable` once when it
  answers. A wake due on it leaves the agent parked with `wake_failing` "host unreachable", and it wakes
  when the host is back. An agent to remove (its ticket finished or closed) on such a host stays, VM
  and disk, and is recorded in memory as pending removal, said once as `agent.remove-waiting`
  (`vm`, `ticket`, `host`); when `look` finds the host answering, each pending removal on it runs and
  gives the usual events. Nothing is persisted: after a restart the first reconcile pass removes
  finished tickets' agents anyway. With one host, a failed look is as it always was: an `error` event, and the pass
  stops there.
- **An agent on a host the configuration doesn't list** (removed or renamed) is on an unknown host: it is
  treated as unreachable, nothing is called for it, one `host.unlisted` event names the host and its
  agents, and `slots.hosts` shows the host as not reachable. Only an agent with no host recorded is the home
  host's. Host names are letters, digits, `.`, `_`, `-`, up to 64, not starting with `.`, as mime takes them.
- **`ls`**: `slots.hosts` is one entry per host, `{"name", "max", "used", "reachable"}`: `max` is null when
  jete sets no limit, `used` counts every VM running there, others' included. `slots.host` (the home
  host's) stays one more release for the web app's older reading. A queued ticket's `waits` is `"slots"`
  when every reachable host is full, `"cap"` when the instance is at `max_agents`.
- **Placement:** a new agent goes to the reachable host with the most free slots, under `max_agents`.
  A host without `max_vms` has the most; a tie goes home. A refusal for want of a slot (exit 75) marks
  that host full and tries the next before the ticket waits. A parked agent wakes on its own host, and
  "making room" parks an agent on the host the wake needs.

## Its GitHub App

regisseur writes ticket state to the work repo, reads the private instance repo, and polls pull
requests and reviews on the product repos, which needs authentication: GitHub allows 60
unauthenticated requests an hour. Its own App, not one of the others:

- **Not the worker's.** Every state change would read as the worker's bot, so the history couldn't
  tell the system from the agent. And the work repo would be within reach of the identity agents
  use, separated from it only by how their tokens are narrowed.
- **Not the human's token.** It would act as the human, with a token lasting up to a year.
- **Not deploy keys.** They push and pull, but can't use the API, which polling needs.

An App's permissions are the same on every repo it's installed on, so they're narrowed per token:
`github-token` mints a token for one repo with only the permissions asked for. regisseur's App has
contents write and pull requests write. regisseur asks for contents write on the work repo, and
read only on the instance repo and the product repos (`github-token --contents` and `--read`); pull
requests write only to post a review the human chose to post (`github-token --reviews`, with
`post_reviews` on). The product repos'
`main` is protected by the ruleset either way. The App is made with
`scripts/create-github-app NAME --permissions contents=write,pull_requests=write` (pull requests read is enough
without `post_reviews`).

regisseur needs its App's name before it can read the instance, so the host's configuration,
`/etc/regisseur/<instance>.toml`, says it too, with the instance repo. `scripts/install-regisseur`
copies both from the instance's checkout, for that run: neither is written to this repo.

## Running it

Like mime and barre: a static binary installed by Ansible (`scripts/install-regisseur`), and
`regisseur serve` as a systemd service per instance, `regisseur@<instance>` ([instances.md](instances.md#several-instances)).
Its state is in `/var/lib/regisseur/<instance>`: the clones of the instance and work repos, and the agents'
state files. Its sockets are in `/run/regisseur/<instance>`. The client commands (`ls`, `show`, `stop`,
`follow`) take `--instance NAME`, which picks that directory's `control.sock`; with one instance on the host
it may be left out, with several and no flag they refuse and name them. `REGISSEUR_SOCKET` still wins.

It runs as the user `regisseur`. The commands it needs as root are allowed by a sudoers file, from
the Ansible role, by exact command and arguments where sudoers can say so:

| Command | For |
|---|---|
| `barre-vm run`, `barre-vm rm` | Booting and removing VMs, with their policy, credentials and mime attachment |
| `agent-credentials` | Giving barre a VM's credentials: the Claude token, and the role's App token for its repo, minted on the host. regisseur never sees them |
| `github-token` | Minting tokens for regisseur's own App, and no other |
| `mime attach`, `mime send --as system …`, `mime inbox`, `mime wait`, `mime ack`, `mime ls`, `mime log`, each with `--instance NAME` right after the subcommand | Its own instance's bus, as `system`, and no other instance's. `--as system` must come first, and mime refuses `--as` twice, so it can't send as the human |
| `jete ls`, `jete exec` | Seeing which VMs are there; preparing the workspace, and running turns |

The Claude token is on the host for this, in `/etc/machinesdancing/credentials/<instance>/claude/token`, the instance's own
(`scripts/install-claude-token --instance NAME` copies it from the Mac); regisseur passes its name to
`agent-credentials --instance`. The service has little systemd
sandboxing: the commands it runs through sudo run in its namespace, and need the host as it is.

`jete exec` is root in any VM, which is fine: every VM is an agent's, and untrusted anyway. What
regisseur reads is partly written by agents: messages (checked by mime), and pull requests. So it
parses them as data. Nothing an agent writes reaches a command line or a shell.

One host, one instance to start. Nothing in its state assumes there is only one. A second
instance on the host gets a regisseur of its own ([instances.md](instances.md#two-instances-on-one-host)).

## Milestones

| | Goal | Done when |
|---|---|---|
| R1 | Ticket to merge, unattended | The human commits a queued ticket to the work repo and does nothing else but answer a question, if asked. regisseur spawns a worker, which gets its `task` over mime, opens a pull request, and sends `ready-for-review`. The ticket moves to `review`. The human merges, and the ticket moves to `done`, with the VM, its credentials and its mime attachment gone. A `ready-for-review` without a pull request gets `not-ready`. An agent over its turn budget ends `blocked`. Every state change is a commit in the work repo, and every message is in mime's record. `regisseur ls` and `follow` show it all as it happens. |
| R2 | Review and main | A review requesting changes reaches the agent as a `review`, and it pushes a fix and sends `ready-for-review` again. A merge into `main` updates the branches of tickets in review, and a conflict reaches the agent as a `conflict`. |

R1 is done: on the host, on 29 November 2026. The ticket `readme-regisseur` was committed queued by
the human; regisseur spawned a worker in a µVM and sent it its task; the agent asked the human a
question over mime and got the answer; it opened pull request #53 and sent `ready-for-review`,
which regisseur checked against GitHub before moving the ticket to `review`. The human merged #53,
and within a minute the ticket was `done` and the µVM, its barre policy and credentials, and its
mime attachment were gone. It took two turns and about 13,000 tokens. On the ticket `test-checks`,
a `ready-for-review` naming a pull request that doesn't exist got `not-ready` with the reason, and
with the worker's budget set to 2 turns for the test, the ticket ended `blocked`, "its budget of 2
turns is spent"; the human then cancelled it, which removed the µVM. Every state change of both
tickets is a commit in the work repo, by regisseur's App or the human, and every message is in
mime's record.

R2 is done: on the host, on 29 November 2026, on the ticket `guide-blocked` (pull request #57). A
merge into `main` of another file (#58) was merged into the ticket's branch by regisseur, in the
agent's clone, as the agent's commit ("Merge main into ticket/guide-blocked"), and pushed; the
ticket stayed in `review`. A merge into `main` that conflicts with the branch (#59, a bullet where
#57 adds its own) was caught: regisseur undid its merge, sent the agent a `conflict` naming
`docs/guides/regisseur.md`, and moved the ticket back to `in-flight`; the agent merged `main`
itself, resolved it, pushed and sent `ready-for-review`, which was checked, and the ticket went back
to `review`. The human requested changes in a review; regisseur sent it to the agent as a `review`
and moved the ticket to `in-flight`; the agent read it with `gh`, pushed the fix and sent
`ready-for-review` again, and the ticket went back to `review`, nine seconds after the review
reached it. The human merged #57, and within a minute the ticket was `done` and the µVM gone. It
took three turns and about 26,000 tokens.

## Later, and how it fits

None of this is at step 7. Each one is checked here against the design, so step 7 builds nothing
that would have to be undone.

- **Reviewers.** A role with its own App, which may read pull requests and comment, but not push.
  A rule spawns one on the same ticket when the worker sends `ready-for-review`. It sends `review`
  to the worker, over an agent-to-agent channel (mime's B2). It delivers messages, not a pull
  request. The human's merge is still what counts, since only the human can update `main`.
- **Workflows.** The instance declares workflows, and a ticket names one (`workflow = "change"`).
  Stages form a graph: each says what it waits for, and a join is a stage that waits on several.
  The ticket records the stages it's at.

  ```toml
  [workflows.change]
  stages = [
    { name = "implement", role = "worker", done = "ready-for-review" },
    { name = "review", role = "reviewer", after = ["implement"], done = "message:approved" },
    { name = "security", role = "security", after = ["implement"], done = "message:approved" },
    { name = "merge", after = ["review", "security"], done = "pr.merged" },
  ]
  ```

  Rules stay, for reactions that aren't stages: updating branches, passing a review on. Work that
  splits into separate deliverables, each worth reviewing or cancelling on its own, is separate
  tickets chained with `after`, not stages.
- **Parallel agents.** Agents in parallel on one ticket each get a branch, `ticket/<id>/<stage>`.
  Combining them is a stage of its own, by an agent or the human: never two agents pushing to one
  branch. Budgets are counted per ticket as well as per agent, so splitting a ticket doesn't
  multiply its spend unseen, and a ticket can have its own cap on slots. Agents on one ticket talk
  over agent-to-agent channels (mime's B2), with regisseur telling each one the others' VM ids.
- **Planners.** Built as the lead ([lead.md](lead.md)), which differs in places: it's started by
  the human from the web app and lives until closed, rather than on a planning ticket. As first
  sketched, a role that proposes tickets: `propose-ticket` to `system`, and a rule writes each
  one as a `draft`, so the human decides what's queued. It has no access to the work repo. It's
  spawned on a planning ticket ("plan X"), so it lives and ends like any other agent. Splitting a
  feature into parts done at once is sub-tickets: each proposed part has `parent` set to the
  feature, its own worker and pull request, and the feature waits on them with `after`.
- **Production.** No agent holds production access, not even through barre: a credential barre
  sets lets the agent do anything it allows. Reading production (logs, metrics) can be a role with
  read-only credentials on named endpoints, like the code host today. A change is a request: the
  agent sends `request-action` ("deploy commit X"), regisseur asks the human to approve that action
  alone, once (principle 8), and the host carries it out with credentials the agent never sees.
  That needs approvals, which aren't designed. They probably come after the web app, which is where
  the human would approve.
- **Schedules.** Recurring work is a ticket made from a template on a cron: a file `schedules/<name>.md`
  in the work repo. The id is the schedule's name and the time, so a second pass makes nothing new,
  and a run is skipped while the last one is still open. `origin` says which schedule made it.
  Designed in [schedules.md](schedules.md); S1 (regisseur) and S3 (in the work repo, edited from the web app) are built.
- **Dependencies and priority.** `after = ["other-ticket"]` keeps a ticket queued until those are
  `done`. `priority` orders the queue, then oldest first.
- **Trackers.** A Jira or GitHub Issues connector writes ticket files, with `origin` naming the
  issue, so the work repo stays the truth.
- **Archiving.** Finished tickets would fill `tickets/`: GitHub's web view lists at most 1,000
  files in a directory, and open work gets hard to find among done. Once a ticket is `done` or
  `cancelled`, regisseur moves it to `archive/<year>-<month>/<id>.md`, in a commit of its own, so
  `tickets/` holds only live work and regisseur reads only that. History follows the file
  (`git log --follow`). Ids stay unique across both: regisseur refuses a new ticket named like an
  archived one. Not a directory per state (`tickets/queued/<id>.md`): every change of state would
  be a rename, splitting the history, breaking links (the `task` message's among them), and
  turning the human's edit and regisseur's change, made at the same time, into an edit against a
  rename, the hardest conflict for git. A state field is a one-line change; a ticket moves once.

## Open questions

1. **Waiting VMs.** Answered: parking ([parking.md](parking.md)), built (K1). The original note: An agent keeps its VM running while it waits for an answer or a review,
   which could be days. That's fine for a few agents: The host has 14 GiB, and a VM takes 4 GiB
   (`barre_vm_mem_mib`), enough to build Rust.
   The path beyond that, when it's needed: park the VM while it waits. Everything that must
   survive between turns is on its disk: the clone, uncommitted work, and the agent's session,
   which `--resume` continues in a new process. So regisseur stops a VM idle for a while and keeps
   its disk. It boots it again from that disk, in about 1.7 s, when a message for it arrives.
   `max_agents` then counts running VMs, not open tickets. That needs jete to stop and start a VM
   with its disk, which jete's design already leaves for when something needs it, and mime to be
   attached again on start.
2. **After a reboot.** Answered by parking: an agent whose VM a reboot stopped is woken, the normal
   way, instead of being `blocked: VM gone` ([parking.md](parking.md)).
3. **Telling the human.** A question waits until the human looks (`regisseur ls`, `mime inbox`).
   A notification, on the phone for example, may be needed before the web app.
4. **Webhooks.** Polling once a minute is enough for now. A relay, or GitHub Actions calling in
   over Tailscale, if a minute ever matters.
