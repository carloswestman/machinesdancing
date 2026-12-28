# Operating — notes

**Status: notes, not a design yet.** What we've worked out so far, kept so the design starts from it.
Nothing here is decided until the design is written and reviewed.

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
   reads through barre; proposed tickets as drafts. No writes.
2. **Approvals.** Writes as exact actions the human approves, carried out by the host.
3. **Silos.** Declared action classes with limits, undo and a stop; autonomous inside.
4. **Earned promotion.** Checks after each action, and approval records that move classes in and
   out of a silo.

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
