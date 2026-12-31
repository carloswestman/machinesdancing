# Operating — notes

**Status: step 1 designed ([Step 1 in detail](#step-1-in-detail-reads-and-proposals)); the rest are
notes.** Notes are what we've worked out so far, kept so the design starts from them; nothing in them
is decided until designed and reviewed.

## Why

Agents operate as well as build. An operator reads what it's allowed to read, and proposes what it
wants changed: one exact action, which the human approves and the system carries out with
credentials the agent never holds. Actions the human has declared safe run without asking;
everything else waits for a yes.

It's how people already work with a coding agent at the terminal: "run this for me", or "propose it
and I'll confirm". There, the agent holds the human's credentials on the human's machine, the
approval is a prompt, and the record is a transcript. Here, the approval, the credentials and the
record move out of the agent's hands and into the system, as the vision says: formalize a practice
that already exists.

| | An agent at the terminal | machinesdancing |
|---|---|---|
| Who proposes | The agent, in the human's terminal | An operator, in its VM |
| What is approved | A command in a prompt | One exact action, shown in the web app |
| Whose credentials | The human's: the agent can run anything the human can | The system's, added outside the VM |
| Who runs it | The agent | The host, after the approval, as approved |
| The record | A transcript | Proposal, approval and result, kept like every message |
| "Just do it" | The agent decides | Action classes the human declared safe run; the rest ask |

## Three tiers

1. **Reads run, through barre.** Status endpoints, a read-only database user or replica, logs and
   metrics on named endpoints. Credentials added by barre, every call recorded, no approval. Most
   of what an analyst or a monitor needs.
2. **Writes need the human's approval, per action.** The agent sends `request-action` with the
   exact command or call ("rerun job X", "restart service Y on host Z"); the human approves that
   one action; the host carries it out with credentials the agent never sees (principle 8). Needs
   approvals (not designed; sketched in [regisseur.md](regisseur.md#later-and-how-it-fits)) and a
   host-side executor for actions that aren't HTTP.
3. **What isn't declared doesn't exist.** Deny by default (principle 4).

## Reads, in practice

Reads aren't only for an analyst: a worker fixing code that handles production data needs samples
of it, and needs to check its fix against the real thing.

- **Read-only comes from the credential.** barre's rules are whole hosts and ports; it adds a
  credential's header but doesn't filter by path or method. So the credential itself is read-only:
  an API key that can only read, a database user with only `SELECT`, a cluster service account
  allowed only `get`, `list`, `watch` and logs. The system that owns the data enforces it, which is
  the stronger guarantee. (Path and method rules in barre, for an API with no read-only key, would
  be a small addition: it already terminates TLS for names that carry a credential.)
- **Load is bounded by the owner of the data:** a replica where there is one, statement timeouts on
  the database user, rate limits on the key.
- **Databases aren't HTTP.** barre proxies HTTP(S). For SQL, in order of preference: start with the
  HTTP APIs and see whether SQL is missed; then a narrow read gateway (read-only SQL over HTTP, with
  timeouts and row limits) reached through barre; a database path in barre last.
- **What a read brings in is untrusted.** Content from outside (web pages, documents) can carry
  instructions. An agent that reads it holds no write credentials and reaches only declared hosts,
  and its output is reviewed.

## Actions, declared once

A write is never a free-form command from an agent. Each action is declared in the instance: a
name (`rerun-job`), its parameters with their checks (a job id, a commit), the command template
the host runs, and whether it needs approval. The agent asks for the action by name with
parameters; the host validates them, and runs the template with credentials the agent never
sees. A one-off command the human approves word for word is the only exception. The instance's
runbooks (procedures) are where the templates come from: each runbook that touches production is a
sequence of reads and actions.

Code that describes infrastructure (manifests, infrastructure as code) isn't an action: it's a
change in a pull request. Where the infrastructure syncs from the repository, the human's merge is
the approval; where it doesn't, applying it is an action.

**Until approvals exist,** the same flow works by hand: the agent asks the human with a
`question` ("please rerun job X with commit Y") and is parked; the human runs it (or has their own
terminal agent run it) and answers with the result; the agent wakes and goes on. Which actions come
up most, in those questions, says which to declare first.

## Silos: autonomy inside enforced limits

Over time some operators need to act without asking. A **silo** is a declared boundary inside which
an operator may act alone. The human defines it in git; the agent can't widen it. Each part is
enforced outside the agent (principle 1):

| Part | What it means | Enforced by |
|---|---|---|
| Reach | What it can touch: a database user granted only its own schemas, a token for its own service, its own hosts | Scoped credentials, added by barre |
| Actions | The classes it may take alone ("rerun a job", "restart a worker", "pause a queue") | barre's rules and the host's executor |
| Limits | How much: actions per hour, size, spend, time windows | Counters in barre, as it already limits egress |
| Undo | An autonomous action is reversible; an irreversible one always asks | Classified when the action is declared |
| Stop | One action freezes the silo: credentials revoked, pending actions dropped | barre, which holds the credentials |

Crossing the boundary (another silo's data, an irreversible action, past a limit) is a request for
the human's approval.

**Managing the risk:**

- **Blast radius by construction.** The silo's credentials can't reach what it doesn't own,
  whatever the agent decides.
- **Autonomy earned from the record.** A new action class starts as approval-required. The record
  shows how often the human approved it unchanged; past a bar (say 30 in a row) the human promotes
  the class into the silo, in one commit. An incident demotes it.
- **Every action declares its expected result**, checked after ("job rerun: status ok within 10
  minutes"). A failed check undoes the action if it can, and freezes the silo if it can't.
- **Automatic freezes** on unusual patterns: a burst of actions, repeated failures, a limit hit. The
  human is told.
- **Recorded like the rest.** An autonomous action is recorded exactly as an approved one, for
  audit after the fact.
- **Autonomy depends on the model.** A weaker model (a local one, see
  [local-models.md](local-models.md)) may hold a smaller silo than a stronger one.

### A break-glass operator

The broadest silo: an operator that runs commands without asking, for a bounded time. An agent goes
wrong worst when it combines three things: input someone untrusted can shape, power over important
systems, and acting without a check. Allow at most two (the "rule of two"). So:

| Safeguard | What it means |
|---|---|
| Only the human commands it | Its inbox takes the human alone; no other agent can ask it for anything (principle 7) |
| No untrusted input | It doesn't read outside content; agents without its power do |
| Time-boxed | Granted for a window, then it expires and its credentials are revoked |
| Irreversible actions still ask | Deleting data, destroying infrastructure, touching backups |
| Credentials outside the VM | Commands run through the host's executor: it can use the credentials, not take them |
| Watched and recorded | Every command and its output in the record, live in the web app, with a stop |

It's what a human already has with a terminal agent running on their own credentials, made safer:
the keys stay out of the agent, the grant ends, and nothing else can reach it. It comes after
approvals, when the approval record shows where the line between "runs" and "asks" belongs.

**How it maps onto what exists:** the instance is the outer wall (its own credentials, egress and
conversation, drilled in P2); a role is who acts; barre is where reach, limits and the stop are
enforced. Missing: approvals, the host-side executor, checks after each action, and the record of
approvals per action class.

## Ticket sources

Work starts as a ticket. Today the human writes every one. Other sources make tickets the same way,
and everything after (queue, slots, placement, roles, review, parking) is unchanged:

| Source | State |
|---|---|
| The human writes a ticket | Built |
| A schedule makes one from a template | Sketched ([regisseur.md](regisseur.md#later-and-how-it-fits)): an id from the template and date, skipped while the last run is open, `origin` naming the schedule |
| An event makes one (a check failing, an issue opened, a webhook) | Not designed |
| An agent proposes one; the human approves the draft (or a rule queues it) | Sketched (a planning role, `propose-ticket`) |
| A tracker connector writes ticket files | Sketched |

The first real need: an instance's recurring check on the output of its data pipeline, which reads
quality data, reports, and proposes a fix ticket when quality drops. That's step 1 below.

## Steps, each useful alone

1. **Reads and proposals.** Schedules; a role that delivers a report rather than a pull request;
   reads through barre; proposed tickets as drafts. No writes. Designed below.
2. **Approvals.** Writes as exact actions the human approves, carried out by the host.
3. **Silos.** Declared action classes with limits, undo and a stop; autonomous inside.
4. **Earned promotion.** Checks after each action, and approval records that move classes in and
   out of a silo.

## Step 1 in detail: reads and proposals

Agents read production and propose work; nothing writes. Six parts, each a ticket or two, each
useful alone. Parts 1 and 5 are deferred: the first instance started with an empty backlog instead
of moving its tickets in, so neither has a need yet. Each says what would bring it back. The first instance to use it moves an existing practice in (agents in terminal
sessions, tickets as files in the code repos, runbooks next to the code) and has a recurring
check to run.

### 1. Dependencies and priority on tickets

**Deferred** until a backlog needs ordering that a human can't keep by queueing in order.

Two optional fields in a ticket's front matter, in `types/ticket.json` and in `$defs/authored` (so
`propose-ticket`, the web app's form and `write` take them):

```yaml
after: [other-ticket, another]   # ids in the work repo
priority: high                   # urgent | high | normal (default) | low
```

- **`after`**: a queued ticket isn't started until every ticket it names is `done`. One that names a
  `cancelled` ticket stays queued and is shown as waiting on it, for the human to edit. At write,
  regisseur refuses an id that doesn't exist and a cycle.
- **`priority`**: the queue starts the ready ticket with the highest priority, then the oldest, as
  now. Four levels, words not numbers; an instance moving tickets in maps its own levels onto them.
- **The web app**: the queue shows each ticket's priority, and "waits on X" for one held by `after`;
  the draft form edits both.

### 2. Schedules

A schedule makes a ticket from a template on a timer. In the instance:

```toml
[[schedules]]
name = "pipeline-check"                 # becomes the ticket id's prefix and the origin
template = "schedules/pipeline-check.md"
cron = "0 7 * * 1-5"                    # five fields
tz = "UTC"                              # default: the host's
state = "queued"                        # or "draft": the human queues each run
```

- **The template** is a ticket file in the instance repo: front matter (`title`, `repo?`, `role?`,
  `priority?`) and the body. Not the work repo: what runs on a timer is the instance's
  configuration, reviewed like the rest of it.
- **Each run** writes `tickets/<name>-<yyyymmdd-hhmm>.md` with `origin: schedule:<name>`, committed
  by regisseur's App like any ticket. The id comes from the scheduled time, so a second pass for the
  same time makes nothing.
- **Skipped while the last run is open:** a run whose previous ticket isn't `done` or `cancelled`
  writes nothing and records `schedule.skipped`.
- **Missed runs** (regisseur down): at start, one run for the latest missed time, none for older
  ones.
- **The web app**: the Instance tab lists each schedule with its next and last run.

### 3. A role that delivers a report

`delivers = "report"`, beside `pull-request` and `messages`. A report role works its ticket and
ends it with a `report` message to `human`:

- **`report`** (`types/report.json`): `text`, `refs` (evidence, principle 11), and optional
  `findings` (one line each). A new type because regisseur reads it: on a report, the ticket is
  `done` (`reason: "reported"`) and the VM goes, as on a merge.
- **It may propose tickets** with `propose-ticket` to `system`, as the lead does. They become
  `draft`s, counted against the role's `drafts` limit.
- **Unlike a lead**, several may run at once, and none waits for the human: it ends with its report.
  Its budget and parking apply as for a worker.
- **Clones read-only** of its role's repos, as for a lead, with `agent-credentials --read`.
- **The web app**: the report on the ticket, rendered, and in the timeline; a report with proposed
  drafts shows them under it.

### 4. Static credentials

barre already sets any header for any name (`NAME[:PORTS]@CREDENTIAL`); what's missing is a
credential the host holds that isn't minted. The instance names it and the role uses it:

```toml
[credentials.status-api]                # the name the rules use
# ca = true                             # its endpoint's certificate is signed by a private CA,
                                        # installed with the credential
[roles.worker]
allow = ["...", "status.internal.example:443@status-api"]
```

- **On the home host**: `scripts/install-credential INSTANCE NAME` reads the header line
  (`X-Api-Key: …`, `Authorization: Bearer …`) on standard input, and with `--ca FILE` a CA
  certificate, into `credentials/<instance>/static/<NAME>/` (root, 0600), like the Claude token.
  Never in git.
- **Delivery**: `agent-credentials --static NAME...` gives each to barre for the VM (locally, or with
  `--to` on another host), when the VM starts and when it wakes. regisseur passes the names the
  role's rules use and never sees a value.
- **Checks**: regisseur refuses to load an instance whose rules name a credential that's neither
  built in (`claude`, `github-git`, `github-api`) nor declared, and an agent whose host lacks a
  declared credential doesn't start (`credential NAME isn't installed`), shown on the ticket.
- **barre**: for a credential with a CA, it verifies that name's upstream certificate against that
  CA (a cluster's API server, an internal service). Today it uses the system's roots.
- **Read-only is the credential's** (see [Reads, in practice](#reads-in-practice)): the instance's
  owner makes a read-only key; barre doesn't filter paths or methods.

### 5. The work repo, readable by every agent

**Deferred** until a worker needs another ticket or an investigation to do its own; until then the
ticket's text carries what it needs.

Workers get no token for the work repo, and can't: one GitHub token per VM, and a worker's must
write its code repo. So the host copies it in. Before each turn, regisseur puts the work repo's
`tickets/` and `investigations/`, at its current commit, into the VM at `~/work/` through
`jete exec` (a tar on standard input, replacing the last copy). It's read-only by construction:
nothing goes back. The lead reads the same copy instead of `gh`.

### 6. Left out of step 1

SQL through a read gateway (when the HTTP APIs prove not enough), path and method rules in barre
(when an API has no read-only key), approvals and actions (step 2). Until step 2, an action is a
`question` to the human, and the agent is parked while it waits ([Actions, declared
once](#actions-declared-once)).

### Tickets and the drill

In order, each merged and deployed before the next depends on it:

1. Static credentials (install script, `agent-credentials`, regisseur's checks, barre's CA).
2. `delivers = "report"` and `report` (regisseur, types, web app).
3. Schedules (regisseur, Instance tab).

Parts 1 and 5, when their need shows, are a ticket each, in any order.

**Milestone O1**, on a throwaway instance or a quiet one: a schedule makes a ticket at its time and
a second pass makes nothing; a report role reads an endpoint through a static credential (its key
never in the VM, its requests in barre's log), reports, proposes one draft, and ends; a run
overlapping an open one is skipped; a missing credential refuses the load or the start with its reason.

## Where machinesdancing sits

machinesdancing is the governance layer, and the agent inside the VM is replaceable. Claude Code
runs there today; another harness (for local models) can run there later. Single-agent tools and
personal assistants (Claude Code at a terminal, Hermes Agent, OpenClaw) are strong at the agent loop,
breadth and integrations; machinesdancing doesn't compete on those. What it adds is what lets agents
work on real systems: deny by default, credentials never in the VM, strict channels, approval per
action, a durable record, isolated instances, the owner's hardware. A sandbox that holds no standing
credentials is the point, not a detail.

Borrow ideas rather than rebuild products: scheduled work whose results arrive as messages, and
curation of skills as they accumulate.

## How it relates to the rest

- **Verified delivery** ([verified-delivery.md](verified-delivery.md)) is the same idea for code:
  merging by rule for low-risk classes is a silo for merges.
- **Local models** ([local-models.md](local-models.md)): the owner's agents (a researcher, an
  operator) are operators in this sense, and their schedules are ticket sources.
- **Principle 8** says who designates the actions that need approval; declared-safe classes are
  that designation, recorded in git.
