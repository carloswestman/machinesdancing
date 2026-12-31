# mime — design

mime is the agent message bus: every message between an agent and the system, the human, or
another agent goes through it. It delivers a message only over a channel the configuration
declares, checks it against its type's schema, rejects it with a reason the sender can act on, and
records it. Its place in the whole is in [architecture.md](../architecture.md#the-bus).

The name is from ballet, like jete's and barre's: mime is the fixed vocabulary of gestures dancers
use to talk to each other on stage, where a gesture outside it means nothing.

## Scope

**Does**

- Take messages from agents, over vsock, and from the human and the system, on the host.
- Know who sent each one from the connection it came on, never from the message (principle 7).
- Accept a message only if a channel allows its type from its sender to its recipient, and its
  body matches the type's schema (principles 4, 5, 6). Otherwise reject it, with the reason.
- Hold accepted messages until their recipient reads them, across restarts.
- Record every message, accepted or rejected, durably (principles 9, 16).

**Does not**

- Run agents, or put messages into a running agent program. The *runner* does that, through each
  program's harness adapter ([architecture.md](../architecture.md#harnesses-plug-and-play)), for
  regisseur; `claude-vm` does it by hand today (see [Delivery](#delivery)).
- Know about roles, tickets or workflows. It's told, per VM, which endpoint the VM is and which
  channels and schemas apply, the way barre is told a VM's rules.
- Depend on any agent program, or on jete's layout. Only `mime attach`, run as root, asks jete
  where the VM's socket goes.
- Act on messages. Rules that react to them (open the pull request on `ready-for-review`) are
  regisseur's.

## Decisions

| Topic | Decision |
|---|---|
| The agent's side | A CLI, `mime`, in the guest image, with a skill that teaches it. Not an MCP server. |
| Transport from the VM | vsock, guest to host, port 1025 (jete-agent has 1024). |
| Identity | The per-VM socket the connection arrives on. A process in the VM can't name its sender. |
| Configuration | Per VM, given at boot from the instance (`mime attach`) by whoever sets the VM up, `claude-vm` now and regisseur later, like barre's rules. mime reads no instance itself. |
| Schemas | JSON Schema, one per message type, in the instance. |
| Delivery into the agent | The runner's job. Between turns, by continuing the agent's session, for every program; optionally, for a program that has one, a live input channel. |
| jete-agent | Unchanged. It stays jete's channel for running commands. |
| Storage | Durable, on the host, in `/var/lib/mime/NAME` (one mime per instance, `mime@NAME`): an append-only record and an inbox per endpoint. |

### Why a CLI, not an MCP server

The architecture first had a bus shim in each VM presenting the bus as an MCP server. A CLI is
better here, for the same reason the agent uses `git` and `gh` rather than wrapper tools: agents
already know how to run commands.

- **Nothing runs in the VM between messages.** `mime send` connects, sends, prints the outcome and
  exits. There's no daemon beside the agent program to keep alive.
- **Any agent program can use it,** and so can a person in `jete shell` or a test script. An agent
  program only has to run commands (principle 2).
- **It costs context only when used.** A skill's name and description sit in context; its body
  loads when the agent uses it. MCP tool definitions are there in every session. That
  difference is small for four tools; the first two reasons decide it.
- **The rules aren't in the skill.** `mime types` asks the bus what this VM may send, to whom, with
  each schema. The skill teaches the command; the configuration says what it may do.
- **Enforcement doesn't depend on it.** The bus checks every message, however it was sent. An MCP
  front end over the same protocol can come later, for a program that can't run commands.

### Why not jete-agent

jete-agent could carry messages into the VM, but that doesn't solve the hard part: getting a message
into the agent program's conversation, which needs that program's own interface either way. And
jete-agent runs as root and is how the host controls the VM; widening it with message handling
widens the most trusted thing in the guest. jete stays unaware of the bus, as it is of barre
(principle 2). The runner already reaches the agent through `jete exec`; delivery uses that.

## How it fits

```mermaid
flowchart LR
    subgraph vm[µVM]
        agent[Agent program] -- runs --> cli[mime CLI]
        ja[jete-agent]
    end
    subgraph host[the host]
        bus[mime serve<br/>channels, schemas, inboxes, record]
        setup[claude-vm, later regisseur<br/>sets the VM up]
        runner[runner<br/>for regisseur; claude-vm today]
        human([Human: mime on the host])
    end
    cli -- vsock 1025 --> bus
    setup -- attach, detach --> bus
    runner -- inbox --> bus
    human -- send, read, log --> bus
    runner -- jete exec: start, continue --> ja
    ja -- runs --> agent
```

### Identity from the socket

Firecracker gives each VM's vsock a host Unix socket in the VM's jail; a guest connection to host
port P arrives at that socket's path with `_P` appended (`v.sock_1025`). Only that VM's
Firecracker can connect there, so a connection on it comes from that VM, whatever the message says.

The jail is readable by the VM's own user alone (mode 0700), so `mime serve`, under its own user,
can't make the socket itself. `mime attach`, run as root when the VM is set up, makes it, gives it to the
VM's user, and passes the listening socket to `mime serve` over its Unix socket. mime serve never
needs access to jete's jails. Any process in the VM can use it: identity is the
VM, not the process, as with barre.

Checked on the host, with Python stand-ins for both sides, in a VM booted by `barre-vm run`:

- **Guest to host works through the jailer.** A connection to CID 2, port 1025, from the
  unprivileged `agent` user, arrives at `<jail>/root/v.sock_1025`. Each guest connection is its own
  host connection; three in a row each got their own reply.
- **The socket must be the VM's user's.** Owned by root (0755), the guest's connection is reset at
  once and nothing reaches the listener: Firecracker, running as the VM's user, can't connect.
  Owned by the VM's user (0600), it works.
- **Failing is quick.** With nothing listening, or the socket removed while the VM runs, the guest
  gets `ECONNRESET` within milliseconds, not a hang; the CLI can say the VM isn't attached.
- **The handoff works.** Root bound the socket and passed the listening descriptor (`SCM_RIGHTS`)
  to a process running as `nobody`, which couldn't open the jail; it accepted the guest's
  connections. Root kept nothing open.
- **Identity is the VM, not the process.** Root in the guest arrives the same way as `agent`.
- **jete is unaffected.** `jete rm` removes a jail holding the socket like any other.

jete exposes where a VM's vsock is (principle 2: it serves bytes, it doesn't read them), so mime
doesn't hard-code jete's jail layout.

### Endpoints and channels

An endpoint is a sender or recipient: an agent (by its VM id, in a role), `human`, or `system`
(regisseur, the control plane; it speaks as `system` on the bus). A channel allows message types from one kind of endpoint to another:

```toml
# In instance.toml, given to mime per VM when it's set up.
[mime.types]
# JSON Schema files, in the instance repo, for the instance's own types.
# (What mime serves for question, answer, progress, ready-for-review ... is
# regisseur's: it adds those types, with fixed schemas, to the config.)
handoff = "mime/handoff.json"

[[mime.channels]]
from = "worker"
to = "human"
types = ["question", "progress", "ready-for-review"]

[[mime.channels]]
from = "human"
to = "worker"
types = ["answer"]
```

Everything not declared is refused (principle 4). Agent-to-agent channels are the same, between
roles, addressed by the recipient's VM id, which the system gives the sender (in its ticket, say).

### Messages

mime sets the envelope; the sender gives the type, the recipient, references and the body:

```json
{"id": "01JQ…", "at": "2026-11-28T10:04:12Z", "from": "worker:330789ce", "to": "human",
 "type": "question", "refs": ["https://github.com/OWNER/REPO/pull/35"],
 "body": {"text": "README has two install sections. Merge them, or keep both?"}}
```

`refs` point at the artifacts a message concerns (principle 9). A type's schema can require
evidence (principle 11): a `finding` without a source doesn't pass. Bodies are capped (64 KiB to
start).

### Message types

A channel grants types, so **a type is the unit of permission**. That makes types the platform's
API between sandboxed principals, and they grow slowly. A type earns its place when the platform
must treat it differently: **code reads its fields, or it needs its own permission.** Anything
else is text, with `refs`, in a type that exists.

There are three kinds:

| Kind | Types | Grows when |
|---|---|---|
| **Conversation**, between roles and the human | `question` → `answer` (blocks: the agent waits), `note` → `reply` (doesn't block; a reply names its note), `progress` (needs no answer) | Never: a new topic is text in one of these. |
| **The work contract**, regisseur and a role | `task`, `ready-for-review`, `not-ready`, `review`, `conflict` | The lifecycle gains a step that code acts on. |
| **Proposals**, an action only the human authorizes | `propose-ticket` → `proposed`; `propose-review` (no answer; [lead.md](lead.md#built-l4-part-2-the-lead-reviews)) | A new action an agent may ask for: one type each, `propose-<action>`, so each can be granted on its own. |

#### Asks

Some types are **asks**: when an agent sends one, regisseur records that the agent **waits on the
human, for that message**, until the human's response to that type arrives. There are two:

| Ask (sets the wait) | The human's response (clears it) |
|---|---|
| `question` | `answer` |
| `ready-for-review`, once regisseur accepts it | the `review` regisseur delivers (the ticket goes back to `in-flight`) |

The wait is also gone when the agent is removed (pull request merged, closed without merging, or the
ticket cancelled) and when a `conflict` from main is sent: the work goes back to the agent, not the
human. A clean merge of main into the branch leaves it: still waiting for the human. A new
`ready-for-review` sets it again. No new type, no new state: [regisseur.md](regisseur.md#the-wait-for-the-human)
records it and every view reads it.

A new role adds channels, not types: the lead uses the types above
([lead.md](lead.md#in-the-instance)). When the system has news for a role, it sends `progress`,
as the `notify-proposer` rule does. regisseur's events (`ticket.state`, `turn.started`, …) are
another layer: records of facts for the timeline and the dashboard. They grant nothing, and grow
with what is worth recording.

## The CLI

In the VM, `mime` talks to the bus over vsock:

```bash
mime types                                  # what this VM may send, to whom; each type's schema
mime send question --to human --ref URL <<'EOF'
{"text": "README has two install sections. Merge them, or keep both?"}
EOF
mime inbox                                  # messages waiting; takes nothing
mime wait --timeout 600                     # blocks until a message arrives, then prints it; takes nothing
```

`send` prints the message's id, or the reason it was refused (the channel, the schema error and
where in the body), with exit code 1. The skill says when to use each and how to ask a question:
send it, then end the turn (see [Delivery](#delivery)).

On the host, the same binary talks to `mime serve` over a Unix socket that only root can use,
`/run/mime/NAME/control.sock` for the instance NAME ([instances.md](instances.md)). Every command
below takes `--instance NAME` for it. It may be left out when the host has one instance (one
directory under `/run/mime/`); with several and no flag, mime refuses and names them. It is a flag,
not an environment variable, because `sudo` drops the environment; `MIME_SOCKET` still wins, for
tests. In a VM nothing changes: the bus is over vsock.

```bash
sudo mime ls --instance acme                       # for example
```


```bash
sudo mime attach ID --as worker < channels.json    # at boot: listen for the VM
sudo mime detach ID                                # at removal; messages stay recorded
sudo mime ls                                       # the attached VMs
sudo mime send answer --to ID <<<'{"text": "Merge them."}'    # the human
sudo mime inbox                                    # the human's; --for ID reads a VM's; --after ID skips up to it
sudo mime wait --for ID --after MSG                # the runner, waiting on an agent's inbox past what it has saved
sudo mime ack --for ID --upto MSG                  # removes the messages up to MSG: the reader has saved them
sudo mime log --follow --from ID                   # the record, as it happens
```

`attach` takes the VM's message types, with their schemas, and the channels to and from its role,
as JSON: `{"types": {NAME: SCHEMA}, "channels": [{"from", "to", "types"}]}`, and optionally
`"closed": {TYPE: REASON}` (see [the viewer socket](#the-viewer-socket)). Whoever sets the VM up
builds it from the instance ([instances.md](instances.md#format)); mime reads no instance. A
message is checked against every attached VM's configuration it involves: an agent-to-agent
message must be allowed by both.

## Delivery

mime holds a message until its recipient reads it. How it reaches an agent program depends on the
program, so it's the runner's job, configured per program. Two ways, checked with Claude Code in a
VM on the host:

1. **Between turns, for every program.** Each turn is a run of the program that exits; the next
   continues the same session with a new prompt (`claude -p --resume ID`, `opencode run
   --continue`, `codex exec resume`). When a turn ends, the runner reads the agent's inbox on the
   host; if messages are waiting, it continues the session with them as the prompt. A message can
   wait for minutes or hours: the session is on disk in the VM. In the check, a second turn, run
   later with `--resume`, remembered what the first was told.
2. **During a run, for a program that has an input channel.** Claude Code with `--input-format
   stream-json` keeps running and reads user messages as JSON lines on stdin. In the check, one
   process took a second message 20 seconds after its first turn ended, in the same session. It's
   Claude Code's own interface, so it's an option for that program, never something the system
   depends on.

Within a turn, an agent can also look itself: `mime inbox` at natural points, or `mime wait` in the
background, which some programs report back to the agent when it returns.

`claude-vm` is that runner for now. It runs Claude Code with `--output-format json`, keeps the
session id it returns, and when a turn ends reads the agent's inbox: messages there become the
next turn's prompt, with `--resume`. With none, if the agent's last message since then was a
question (a type in the instance's `wait_after`), it runs `mime wait` on the agent's inbox until
the answer comes. Otherwise the work is done.

The first prompt is a message too: regisseur sends a new agent a `task` from `system`, pointing at
its ticket, and the runner starts the session with it, as it continues the session with every
later message ([architecture.md](../architecture.md#how-a-ticket-becomes-an-agent)). Until
regisseur, `claude-vm` passes the prompt it's given.

A question works the same in every program: the agent sends it and ends its turn, saying it's
waiting. The runner sees an open question and no answer, and waits; the answer arrives, and the
runner continues the session with it. Nothing interrupts a turn, and nothing is lost while the
agent is busy.

Stopping an agent is the same for every program: the runner ends its `jete exec` session, and
jete-agent kills the program's whole process group. jete's protocol also carries signals (TERM,
INT), for a gentler stop, once the runner needs one.

Each program gets its start and continue commands, and the rest of what the runner needs to know
about it, in a harness adapter, kept in this repo since they're facts about the program, not about a
team ([architecture.md](../architecture.md#harnesses-plug-and-play)). A role names its harness in
the instance.

## Storage

| | Where | What |
|---|---|---|
| Record | `/var/lib/mime/NAME/record/<date>.jsonl` | Every message, accepted or rejected (with the reason), in order. Append-only. The bus's log is the record of conversation (principle 9). |
| Inboxes | `/var/lib/mime/NAME/inbox/<endpoint>/` | Accepted messages not yet acknowledged, one file each. `inbox` and `wait` only look (from `after`, if given); `mime ack` on the host removes them, once the reader has saved them. A VM can look, never acknowledge. |
| Attachments | `/run/mime/NAME/vms/<id>.json`, and systemd's file descriptor store | Each attached VM's role and channels, and its listening socket, kept in the service's file descriptor store so a restarted `mime serve` has it again. Gone at reboot, like the VMs. |

## The viewer socket

For a viewer of the bus, the web app first ([web-app.md](web-app.md)), `mime serve
--viewer-group GROUP` also listens on `/run/mime/NAME/viewer.sock`, mode 0660, for that group. It
speaks the same protocol, and mime decides what it may do:

| Op | What |
|---|---|
| `log` | The record after a message id (`after`), oldest first, at most `limit` lines (1,000 by default, 10,000 at most). |
| `follow` | The record after `after`, then each line as it's recorded, after `{"ok": true}`, until the client goes. A client that falls behind is caught up from the files, so it misses nothing. |
| `ls` | The attached VMs. |
| `rooms` | Every room with its members, their rights and `closed`, as `room ls` gives on the control socket. |
| `send` to a room | `to: "room:NAME"`, as `human` always, recorded with `"via": "viewer"`. The rule is any post's: the room is open, `human` a member with the type in its `post`, the body matches the schema. The human's membership decides the type, not the list below. `re` passes through, as on direct sends. |
| `send` | Directly, of type `answer` or `note` only, and as `human`, whatever the request says: the sender comes from the socket, as an agent's does (principle 7). The usual checks apply. The record says `"via": "viewer"`. |

A `note` still needs a channel from `human` to the VM's role, like any message. Attaching a VM may
also close a type to it, with the reason a send of it is refused (`"closed": {"note": "..."}`
beside `channels`); attaching again without it opens it. regisseur closes `note` when the agent's
budget is spent.

Anything else is refused; a refused `send` is recorded like any other. `log` and `follow` work
on the control socket too.

## The relay

On a host without the instance's mime (a second host, [pool.md](pool.md#the-mime-relay)), a VM's
socket goes to a relay instead of `mime@NAME`:

- **`mime attach VM --as ROLE --host HOST`**, on the home host, without `--host` or with the home
  host's name, is as before. With another host it binds nothing (the VM isn't here) and sends
  `AttachRemote { vm, host, config }` with no socket: mime records that VM is attached on HOST, in
  `/run/mime/NAME/vms/<id>.remote.json`, so it survives a restart and goes at reboot. `ls` shows each
  remote VM's host (the first column set is VM, ROLE, HOST); `detach` works for both. `mime serve
  --home-host NAME` says what the home host is called (default: its hostname; Ansible always sets it,
  to the inventory hostname). **It must be the name regisseur calls its home host:** an attach naming
  it binds the VM here, and any other name is taken as a remote host's, so nothing would listen for
  the VM.
- **`relay.sock`**, `/run/mime/NAME/relay.sock`, mode 0660, for the group of `mime serve
  --relay-group`, takes one request, `{"op": "open", "vm": V, "host": H}`. mime answers `{"ok":
  true}` if V is attached on H and has fewer than 16 connections open, and the stream is then V's own
  connection: one request line, one response line, with V's configuration, channels and checks. Any
  other request, or an open for a VM not attached on H, gets an error; an open is recorded as
  `outcome: refused`, with `host`. H comes from the caller, `relay-serve`, which gets it from
  `--host`.
- **`mime relay-serve --instance NAME --host HOST`** is the forced command of a remote host's SSH
  key. On stdin and stdout it speaks newline-delimited JSON frames: `{"op": "open", "conn", "vm"}`,
  `{"op": "data", "conn", "line"}` and `{"op": "close", "conn"}`, each way. Each `open` makes one
  connection to `relay.sock`, naming its fixed HOST. A request line over the usual limit, or a 17th
  open connection for a VM, is answered with the error as the response. It exits when stdin closes.
- **`mime relay --instance NAME --to mime-relay@home --key FILE`**, on the VM's host as user
  `mime` (the unit `mime-relay@NAME`), keeps `ssh -T` to the home host up, reconnecting with backoff,
  and takes the VMs' connections on the sockets `mime attach VM --relay` hands it, through a control
  socket `/run/mime-relay/NAME/control.sock` shaped like mime's (attach, detach; the sockets
  are kept in systemd's store). For each connection it opens a conn on the link and passes the lines
  both ways. When the link drops, every open connection is dropped, and the agent retries as it does
  when mime restarts; nothing is kept on disk. With no link, a VM gets an error saying so.

Nothing runs on a host unless its Ansible variables name remote hosts (`mime_relay_hosts` on the home
host, `mime_relay_to` and `mime_relay_keys` on a remote one).

## Rooms

A room is a named conversation with members, each with rights. Design: [rooms.md](rooms.md).
Direct messages and channels are unchanged.

- **Addresses.** `room:<name>` (`mime send question --to room:ticket:fix-login`). A room's name is
  lowercase letters, digits and `- : _ .`, at most 64. A member is `worker:<vm>`, `lead:<vm>`
  (any `role:vm-id`) or `human`; `system` can't be one.
- **Rights.** `post` (types; implies reading), `read`, `wake` (types that start a turn for the
  member). A member's `read` is true whenever `post` isn't empty.
- **Control socket and CLI** (root, on the host), each idempotent: `mime room create NAME`,
  `join NAME MEMBER [--post T,..] [--read] [--wake T,..]` (replaces the member's rights),
  `leave NAME MEMBER`, `close NAME`, `ls`. Joining a closed room is refused; closing is final;
  creating a room that exists (closed or not) changes nothing; leaving as a non-member succeeds.
  A VM member's role must match the attached VM's, if it's attached.
- **Posting**, from a VM, or as human on the control socket. Refused, and recorded with the reason,
  unless the room exists and is open, the sender is a member with the type in `post`, and the body
  matches the type's schema (the sender's own; for the human, those of the member VMs that have
  the type, which must include one). The post is recorded once, `to: "room:NAME"`; each member
  that reads, but the sender, gets a copy with `wake: true|false`. `re`, an optional message id
  (a ULID), is carried as given, on direct messages too.
- **Detached members** stay members and get no copies while detached: a VM's inbox is read by
  that VM, and a VM attached again is under the same id only after a restart of mime, when it's
  back before anything is posted.
- **`mime rooms`** in a VM lists its rooms with `post`, `read`, `wake` and `closed`. `mime types`
  shows the same under `rooms`, and adds each open room's postable types to `send`, with
  `to: "room:NAME"` and the schema.
- **Storage.** `/var/lib/mime/NAME/rooms/<name>.json`: the room, `closed`, and its members' rights.
  Unlike attachments they survive a reboot.
- **Not yet**: asks (regisseur's record).

## Running it

Like barre: a static binary installed by Ansible (`scripts/install-mime`), `mime serve` as a
systemd service per instance (`mime@NAME`, a template unit) under its own user, sandboxed, with only `/var/lib/mime/NAME` and `/run/mime/NAME`
writable, and no network at all: Unix sockets only. It never opens jete's jails: it gets each
VM's listening socket from `mime attach` (see [Identity from the socket](#identity-from-the-socket)),
and hands it to systemd to keep, so restarting the service, as installing a new build does,
doesn't detach anything. `barre-vm rm` detaches the VM it removes.

The guest image has the `mime` binary, the same one, and its skill, in `agent`'s
`~/.claude/skills/mime`, which regisseur copies in at spawn (source: `crates/regisseur/skills/mime/SKILL.md`).

## Milestones

| | Goal | Done when |
|---|---|---|
| B1 | Ask the human | On a real ticket, Claude Code in a VM asks the human a question with `mime send`, and ends its turn. The human answers on the host with `mime send`. `claude-vm` continues the session with the answer, and the agent finishes the ticket and sends `ready-for-review`. A message of an undeclared type, to an undeclared recipient, or breaking its schema is refused with a reason the agent acts on. Every message is in the record. |
| B2 | Agent to agent | Two VMs in different roles exchange messages over a declared channel, and a channel that isn't declared is refused. |

B1 is done. On a ticket to mention mime in the README, the agent asked whether to list it with
the tools that exist or with what's coming, and ended its turn. The human answered with
`mime send answer`. `claude-vm` gave the answer to the agent as its next prompt, and the agent
opened #43 and sent `ready-for-review` linking it. The record holds all three messages. Nothing
was refused on that ticket. Refusals and their reasons were checked in the bus tests and from a VM
on the host: an undeclared type or recipient, a body breaking its schema, and a VM sending as
someone else. How it's run: [claude-code.md](../guides/claude-code.md#talking-to-it-mime).

## Open questions

1. **Other programs' "continue".** OpenCode's and Codex's continue commands are from their docs, not
   checked. Check each before a role uses it.
2. **Messages during a busy turn** in Claude Code's input channel: queued until the turn ends, as
   expected, or taken in at once. Untested; it decides whether the channel is worth using.
3. **How long a turn may run** is answered: the role's `turn_minutes`; a longer turn is stopped and
   the ticket ends `blocked: turn-timeout` ([regisseur.md](regisseur.md#budgets)). Still open: how
   a waiting agent is woken if the runner itself restarts.
4. **Messages for a VM that's gone.** Kept in its inbox for whoever takes over the work, or
   returned to the sender. Depends on how regisseur hands work over.
5. **Storage.** Plain files are enough for one host and a few agents. SQLite, if queries over the
   record or many inboxes need it.
6. **The skill's home.** In the guest image until the skills disk exists (step 9 of the
   [build order](../build-order.md)).
7. **Schema versions.** Message types change in the instance, while the record keeps messages made
   under older schemas. Whether each message records its schema's version (or hash), and how
   rules and the web app read old ones.
