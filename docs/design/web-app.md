# Web app — design

The web app is the human's view of the system: the agents and their tickets, the messages between
them as they happen, their connections and refusals, their pull requests, and how the work is
going over time. It is also the one place the human can answer an agent or stop one without a
shell. Step 8 of the [build order](../build-order.md). Its place in the whole is in
[architecture.md](../architecture.md#the-humans-view).

It has no ballet name: it is the audience's seat, and the human is the audience.

This is a starting design, for review before any code. The choices of stack, access and place were
the human's, asked and answered over mime; each says so below.

## Scope

**Does**

- Show what is running: the tickets not finished, their states, their agents, their turns and
  spend against budget, and the slots in use.
- Show each ticket as a conversation: its `task`, the agent's questions and progress, the human's
  answers inline, reviews, conflicts, and the checks regisseur made, from mime's record.
- Show the traffic live, as a graph of who talks to whom, and the egress decisions of each VM,
  from barre's log.
- Show how the work is going, from history: throughput, cycle time (the agent's time and the time
  waiting for the human, apart), tokens and turns per ticket and per day against budget, why
  tickets block, failed `ready-for-review`, refusals.
- Act, narrowly: **answer** an agent's question, as `human`, through mime, and **stop** a ticket,
  through regisseur. Nothing else.

**Does not**

- Merge, approve, review, or write to GitHub. Those stay on GitHub (principle 8): a pull request
  is a link out.
- Write tickets or instance configuration. Those are commits to git (principles 9, 15).
- Hold state of its own that matters. Everything it shows is in another tool's record; deleting
  the app loses nothing but its settings.
- Talk to jete, to GitHub or to the internet. It reaches the tools only through their *viewer
  sockets* ([below](#what-each-tool-adds)).
- Run on its own authority: nothing depends on it, so the system runs without it
  ([architecture.md](../architecture.md#the-humans-view)).

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Server | One Rust binary, `webapp`, on **hyper directly** (as barre and regisseur use it), with a small router of our own. See [axum?](#why-hyper-and-not-axum). | The routes are few; hyper is already in the tree. |
| Browser side | React and TypeScript, built with Vite. Tailwind and Radix primitives (the shadcn/ui way: components copied into the repo, not a dependency). Motion for transitions. Recharts for charts. React Flow for the live graph. three.js only later, as a showcase view. The human's choice (option B). | A UI the human runs the system from every day: the graph, charts and timelines need a real front end. |
| Build | Node only on the build machine. `npm ci --ignore-scripts` from a lock file, Vite builds static assets, and they are embedded in the Rust binary. The host gets one static binary, installed by Ansible like the others, and never runs Node or npm. | Same install story as every tool; npm's supply chain stays off the host that holds credentials. |
| Origin | The binary serves the app and a JSON and SSE API on **one origin**. No third-party CDN, font or script: everything is in the binary. | Nothing to fetch from outside, nothing to allow; a strict CSP is possible. |
| Where it listens | On **one configured address**, in the host's configuration (the file Ansible writes), not the instance: on the host, its tailnet address. Never on localhost, the LAN or the µVM network, and it refuses to start if the address is one of those. The human's choice. | Reachability is the boundary. It works on any private network, and it doesn't depend on Tailscale. |
| Who is the human | Whoever reaches it. **No login.** There is one human for now. The human's choice. An identity layer comes with more people or with approvals ([later](#later)). | Honest about the threat: it is the same as access to the tailnet. The checks below cover the browser, which is inside the network when a website isn't. |
| Where it runs | A systemd service under its own user, `webapp`, sandboxed, with no network but its listening address and the Unix sockets. | A web app serving a browser is the most exposed thing on the host; it must hold nothing. |
| Access to the tools | A **viewer socket** in each of regisseur, mime and barre: beside its control socket, the same protocol, a short list of operations, group access for `webapp`. The human's choice. | Each tool narrows what its client can do; the web app holds no root and no broader access ([below](#what-each-tool-adds)). |
| History | A durable, append-only **event record** in regisseur, since agent state is deleted when an agent is removed. The web app computes the dashboard from it and from mime's record. | The charts need the past; the other records don't have turns, tokens or durations. |
| Live updates | Server-sent events, one stream per view, resumable with `Last-Event-ID`. | One-way, plain HTTP, works through hyper without a library. |

### Why hyper and not axum

axum is a thin layer over hyper: a router, extractors for JSON, and tower middleware. It is worth
adding when a service has many routes and wants typed extractors. This one has about fifteen:
read a few lists, a few streams, two writes and static files. A match on method and path, one
function that checks every request ([Security](#security)), and `serde_json` do all of it, and
the checks have one place to live whichever way it's written. axum would add tower, matchit and a
second way of writing handlers to the dependencies of a service whose job is to stay small and
auditable. barre and regisseur already use hyper directly, so the code looks like theirs. We
revisit it if the routes pass thirty, or if the API needs what the extractors give.

### Why a viewer socket in each tool, not the control socket

The control sockets are root's (mime's) or the service's (regisseur's, 0600), and they can do
everything: attach VMs, send as anyone, stop anything. Giving the web app group access to those
would make a bug in it as powerful as root. A viewer socket is a second listener in the same tool,
speaking the same protocol, but the tool checks each request against a list of allowed
operations, so what the web app *can't* do is enforced by the tool, not by the web app's good
behaviour (principles 1, 4). It is the same everywhere:

- a socket in the tool's run directory, `viewer.sock`, owned by the tool's user, group `webapp`,
  mode 0660;
- the same one-line JSON request and response as the control socket, plus streaming for
  `follow`;
- a fixed list of operations. Anything else is refused with `{"ok": false, "error": …}` and
  logged.

The alternatives were worse. Root with `journalctl` and the existing sockets puts the host in the
hands of any XSS. Group membership on the journal (`systemd-journal`) would give the web app the
whole host's journal, not barre's lines only; reading mime's record files directly would not let
mime limit the writes to `answer` from the human.

## What each tool adds

Each addition is small and has the same shape. The cost says what it takes to build and what it
adds to the tool's attack surface.

### regisseur: viewer socket, an event record, and a few more fields

| Addition | What |
|---|---|
| Viewer socket | `/run/regisseur/<instance>/viewer.sock`, group `webapp`. Operations: `ls`, `show`, `instance`, `follow`, `stop`, and `write`, `queue`, `discard` (L1) from [Watching it](regisseur.md#watching-it), and the new `events` below. Nothing that sets a state but `stop`, which is the human's `cancelled`, and `write`, `queue` and `discard` for tickets ([lead.md](lead.md#part-1-tickets-from-the-web-app)). |
| `ls` gains | The slots (`max_agents`, in use), the queue's length and order, each ticket's budget limits next to its spend, and the VM id of each agent (so the web app can join it with mime's and barre's records). |
| Event record | `/var/lib/regisseur/<instance>/events/<date>.jsonl`, append-only, one line per event: a state change (ticket, from, to, reason, by whom), a spawn or a removal (agent, VM id, role), a turn started or ended (agent, turn number, duration, tokens in, out and cache, outcome), a check of a `ready-for-review` (passed or why not), a budget reached, a conflict or review delivered. A line has an id, a time and a schema version. Today `follow` streams events from memory, so the record is new, and `follow` is rebuilt on it: it reads from the record and then streams what is appended. |
| `events` | Reads the record from a time or an id, so the web app builds its history on start and after a gap, and `follow` continues it. |

*Cost.* A second listener with an operation filter (small; regisseur already has the listener);
the event record itself, which is new (every event written to a file, with a schema); rebuilding
`follow` on it, so it can resume from an id and doesn't lose what happened while a client was
away; a retention policy for the files. The agents' state files are untouched. The event record is also
the missing half of budgets: tokens and turns per ticket are in it.

The record doesn't replace the work repo, which holds the tickets and every state change as
commits (principle 9). It adds what git doesn't have: turns, tokens and times.

### mime: viewer socket, with `follow` and one write

| Addition | What |
|---|---|
| Viewer socket | `/run/mime/NAME/viewer.sock`, group `webapp`. Operations: `log` (the record, from an id or time, filtered by endpoint, ticket ref or type), `follow` (the record as it grows, one JSON line each, accepted or rejected), `ls` (the attached endpoints), and `send`, **only** of type `answer`, **only** from `human`. |
| `follow` | New in the service. Today `mime log --follow` is the CLI tailing the record files, not an operation on the control socket, so the service needs a way to stream the record as it grows, with a starting id so a client can resume without gaps. |
| `send` as `human` | The sender is taken from *which socket the connection came on*, as an agent's is from its vsock (principle 7): the viewer socket's sender is `human`, whatever the request says. The usual checks still apply: the channel `human` to the agent must allow `answer`, and the body must match its schema. The record gains a field, `via: "viewer"`, so the human can tell an answer sent through the viewer socket from one sent from a shell (principle 16). mime says which socket, not which program: it knows nothing of the web app (principle 2). |

*Cost.* A second listener (as for `attach`, which already hands mime sockets), a per-socket
operation list and fixed sender, one field in the envelope, and a `follow` operation, which is
the largest part: the service has to notify its listeners of each message it records, and read
the record from an id. mime's
checking is not touched: a message from the web app is checked like any other.

An answer should point at the question it answers. `answer`'s schema in the instance would carry
the question's id as a `ref`, which the app fills; whether mime or the schema enforces that is an
[open question](#open-questions).

### barre: a read-only viewer for its log

| Addition | What |
|---|---|
| Viewer socket | `/run/barre/viewer/viewer.sock`, group `webapp`, read only: `follow` (the record after an id, then decisions as they happen), `log` (the record in pages, as mime's) and `recent` (the last N, filtered by VM id). No writes, and nothing about policy or credentials. |
| What flows | The log lines barre already writes to the journal: one JSON line per DNS query and per connection, with VM id, name, port, decision and reason, bytes and duration ([barre.md](barre.md)). Credentials never appear in them: barre logs a header's *name*, never its value. |

*Cost.* A broadcast to the listeners, a listener, and the record barre keeps
([barre.md](barre.md#the-record)): a file per day of the lines it logs, which `follow` and `log`
read, so a reload or a restart of barre loses nothing the app shows. A ring buffer of the newest
lines in memory is only a cache. barre has no new dependency and its policy path is untouched: the
record is written from a queue, and a full disk drops lines, not connections.

### jete: nothing

The web app never talks to jete. Which VMs exist, with their ids and addresses, comes from
regisseur's `ls`, which already asks jete. If the human wants a VM's detail, they use `jete ls`
on the host. The one thing jete provides is its firewall, which keeps the µVMs away from the web
app ([Reach](#who-can-reach-it)).

## How it fits

```mermaid
flowchart LR
    human([Human: browser on the tailnet])
    subgraph host[the host]
        subgraph web[webapp, user webapp, sandboxed]
            srv[webapp<br/>hyper: API, SSE, embedded SPA]
        end
        cp[regisseur<br/>viewer.sock; event record]
        bus[mime<br/>viewer.sock; record]
        gw[barre<br/>viewer.sock; recent log]
        jete[jete<br/>firewall]
        vms[µVMs]
    end
    human -- HTTP, one address --> srv
    srv -- ls, show, follow, events, stop --> cp
    srv -- log, follow, ls, send answer as human --> bus
    srv -- follow, recent --> gw
    vms -. cannot reach .-x srv
    jete -. drops .-> vms
```

Dependencies go one way: the web app uses the three tools through their viewer sockets, and none
of them knows it exists beyond the socket's group. A tool whose socket has no client works as it
did. The web app's own API (below) is for the SPA alone and is not a public interface.

### The API

JSON for reads, SSE for streams, the same origin as the app. Names are a sketch.

**Instances.** The host runs one regisseur and one mime per instance
([instances.md](instances.md#several-instances)), and the app shows all of them. Every route
that reads or writes an instance's state is under `/api/i/<name>/`: the table's routes, from
`tickets` to `egress/stream`, with that prefix (`GET /api/i/acme/tickets`, `POST
/api/i/acme/answer`). The name is the one in the path and nowhere else: no route takes the
instance from the body or a header, and a write is checked against that instance only. The
CSRF token, the Origin and Host checks and `GET /api/session` are the app's, not an instance's,
and stay at the top. `GET /api/instances` lists the names, `{instances: [...]}`, in the order of
the configuration. An unknown name is `404 {error: "no such instance"}`, which lists none of
the names. The routes without a name (`/api/tickets` and the rest) answer for the instance when
the host has exactly one, so a tab that was open across the deploy keeps working, and with
several are `400` naming `/api/i/<name>/`. Nothing in the table changes with the prefix except
where it says so.

| Route | Gives |
|---|---|
| `GET /api/tickets`, `/api/tickets/:id` | regisseur's `ls` and `show`, which also say `work`, the instance's work repo (`https://github.com/OWNER/REPO`): what a ticket's file URL, `<work>/blob/HEAD/tickets/<id>.md`, starts with. `/api/tickets/:id` has the ticket's `text` whatever its state (the Messages facts pane's Ticket section); the list has it only for a ticket that hasn't started, as it is polled often and texts can be 64 KiB. `/api/tickets?finished=N` (0 to 200, 20 by default) also lists the N most recently finished tickets, newest first, after the others; the board shows them below, quieter, each opening its conversation |
| `GET /api/schedules` | regisseur's `schedules`: each schedule in the work repo, `{schedules: [...]}`: its fields (`name`, `title`, `role`, `repo`, `cron`, `tz`, `state`, `followed_by`, `paused`), its template `text`, `next` (none while paused), `last` and `last_ticket`, and `runs` (its tickets, newest first: `ticket`, `title`, `state`, `reason`). A file that doesn't parse has only `name` and `error` |
| `GET /api/instance` | regisseur's `instance`: the configuration it runs, read-only, and the commit it loaded ([regisseur.md](regisseur.md#watching-it)). The instance's, as set out in its repo's `instance.toml` and role files: it names credentials and holds none |
| `GET /api/tickets/:id/messages` | The ticket's conversation: mime's record, for the ticket's agents and `system`/`human` messages with its refs. A `task` or `propose-review` is the ticket's when its refs hold the whole URL of the ticket's file in this instance's work repo, not the ending `/tickets/<id>.md`, which two work repos can share |
| `GET /api/rooms` | mime's viewer `rooms` ([rooms.md](rooms.md)): `{rooms, complete}`, each `{name, members, human, closed, last, waiting}`: the members with their rights, the human's own rights (`null` if it isn't a member), `closed`, the time of the last accepted post, and what it waits on the human for (`{message, type, from}`, else `null`): its oldest ask, a `question` from a member or a `propose-…` post, that no later accepted `answer` of the human's closes (an answer closes the asks its `re` or refs name, or, naming none, the earlier ones). A closed room waits on nothing. Answered from what the app holds, like `/api/metrics`: the last post and the asks are summaries built on start from mime's record (the metrics' 30 days) and kept current from `follow`, so a request reads no record (only mime's `rooms`); `complete` is `false` until the first read has begun. Only a ticket's rooms are listed in the console |
| `GET /api/rooms/:name/messages` | The room's posts from the record (`to: "room:NAME"`), oldest first, `{room, messages, complete}`, as `/api/tickets/:id/messages` gives a ticket's. `400` for a name that isn't a room's (lowercase letters, digits and `- : _ .`, at most 64) |
| `GET /api/tickets/:id/events` | The ticket's timeline: its events from regisseur's record, oldest first, as recorded (`{ticket, events, truncated}`): `ticket.seen`, `ticket.state` (`from`, `to`, `by`, `why`, `kind`, `via`), `agent.spawned` (with its budget) and `agent.removed`, `turn.started`, `turn.ended` (seconds, tokens and their split), `not-ready` (`kind`), `review`, `review.posted`, `ask.dismissed`, `conflict`, `branch.updated` and `error`. A field an event from before #84 lacks is absent, never made up. `404` for a ticket regisseur doesn't know (it is asked `show`, which reads no record); `503` while the first read of the record isn't done. Answered from the aggregates `/api/metrics` holds: each ticket keeps these events (at most 2000, newest kept, then `truncated` is `true`), added on the first read and by `follow`, dropped with the ticket when it is older than the window; a request reads no record |
| `GET /api/stream` | SSE: the instance's regisseur's events and mime's records, and barre's lines for its VMs ([below](#barres-lines-and-the-instances-vms)), merged, each with its source and id (the cursor, `r=…;m=…;b=…`, covers all three, and is the instance's: a cursor of one instance means nothing to another). The one stream a tab follows for an instance ([below](#milestones)) |
| `GET /api/history?day=YYYY-MM-DD` | One UTC day of regisseur's events and mime's record, for the replay of W4 (below): `lines`, each `{source, id, event}` as `/api/stream` sends them, merged by time (regisseur's first at a tie), and `barre`, which holds barre's refusals of that day from its record (`available`, `truncated`, `lines`). Read-only, behind the same Host and Origin check. `400` for anything but a real date; `503`/`502` as the other reads when regisseur or mime can't answer (barre being down only says so in `barre`). At most 50 000 lines of regisseur's and mime's together (`cap`; `truncated` says the day had more, and what is returned is its first). Read as the dashboard reads the records: pages of 1000 from a start id made from the day's first millisecond, until a page is short or a line is past the day, so a day costs one call per 1000 lines per tool; barre is asked for its `refused` lines only, with a cap of its own |
| `GET /api/egress?since=MS&until=MS&bucket=MS[&vm=ID]` | barre's record of the window counted by endpoint (the name barre handed out, else the address and the name asked for) and bucket: connections and lookups, refused, bytes, last seen, whether it was there the day before, and the agents. For a window with too many lines to send; `through` is the id of the last line counted, and the page adds the stream's after it |
| `GET /api/egress?vm=ID`, `/api/egress/stream` | barre's `recent` and `follow`, per VM. `recent` reads barre's record, so an agent's whole egress shows (up to `n`, 5,000 at most), not only what barre holds in memory |
| `GET /api/metrics?range=1d\|7d\|30d` | The dashboard's numbers ([below](#the-views)), 7 days by default (`400` for another range). Answered from aggregates held in memory, built on start from the last 30 days of regisseur's event record, mime's record and barre's refusals (barre's `log` with `refused`) and kept current from `follow`: a request reads no record. A range is the last N UTC days, today included. Each section (`throughput`, `cycle`, `usage`, `blocked`, `failed_ready`, `refusals.mime`, `refusals.barre`) says `available` and, if not, which tool (`unavailable`) it waits for; `sources` says whether each tool answers now; what a pre-#84 event can't give is counted (`gaps`, `post84_since`, `interrupted_turns`), not guessed |
| `GET /api/session` | A fresh CSRF token (`{"token", "expires_in"}`; [Security](#security)) |
| `POST /api/answer` | `{ticket, question, text}`: an `answer` to the agent that asked, as `human`, with the question's id in `refs`. Answers `{id}`, the message's. `403` without a valid token in `X-CSRF-Token` or without the app's own Origin; `409` if the question isn't an open question of the ticket; `422` with mime's own words if mime refuses it |
| `POST /api/note` | `{ticket, text, to?}`: mime's `note` as `human` to the ticket's agent, with the ticket's file URL (the ref of its `task`) in `refs`, so the note and the agent's `reply` are in the ticket's conversation. Answers `{id}`. `400` if the ticket isn't a ticket id, the text is empty or over 16 KiB (16 384 characters), or the ticket has several agents and `to` is missing; `409` if the ticket has no agent now or `to` isn't one of them; `403` as `answer`; `422 {error, tool: "mime"}` with mime's own reason when it refuses (no `note` channel in the instance, the budget spent) |
| `POST /api/rooms/:name/messages` | `{type, text, re?, refs?}`: mime's `send` to `room:NAME` through the viewer socket, always as `human`; mime checks that the room is open, that the human is a member with `type` in its `post`, and the body. Answers `{id}`. `403` as `answer`; `400` for a name that isn't a room's, empty text or over 16 KiB, a `type` or `re` that isn't one's shape, or more than 16 refs; `422 {error, tool: "mime"}` with mime's reason when it refuses (no such room, a type the human may not post) |
| `POST /api/tickets/:id/post-review` | `{proposal, verdict, text}`: regisseur's viewer op `post-review`, which posts the lead's proposed review (`proposal`, the id of its `propose-review`) on the pull request of ticket `:id` as regisseur's App, with the verdict and text as the human has them (edited or not). Answers `{ticket, proposal, verdict}`. `400` for a body of other fields or a proposal that isn't a message id; `403` as `answer`; `422 {error, tool: "regisseur"}` with regisseur's reason when it refuses (the instance doesn't turn `post_reviews` on, the proposal isn't an accepted `propose-review` of this ticket's pull request, the ticket isn't in review, the proposal names no commit or the head moved, an empty or over-64 KiB text) or GitHub's own words when GitHub does. A posted review is `review.posted` in the ticket's timeline and ends the proposal's wait |
| `POST /api/tickets/:id/dismiss` | `{message}`: regisseur's viewer op `dismiss`, which sets aside a proposal of ticket `:id`: an accepted `propose-review` in its room or a `propose-ticket` from its record. It records `ask.dismissed` (ticket, message, `via: "viewer"`, `by: "human"`), which is on the ticket's timeline, and ends the proposal's wait: the room summary drops it as it does a posted review. Answers `{ticket, message}`. `400` for a body of other fields or a message that isn't an id; `403` as `answer`; `422 {error, tool: "regisseur"}` with regisseur's reason when it refuses (a question is answered, not dismissed; not an open proposal of this ticket's; dismissed already) |
| `POST /api/stop` | `{ticket}`: regisseur's `stop`. Answers `{ticket, state: "cancelled"}`; `404` for a ticket regisseur doesn't know, `409` with regisseur's words if it refuses |
| `POST /api/tickets` | `{id, title, text, repo?, role?, state}`: regisseur's `write`, a new ticket as a `draft` or `queued`, or the edit of an existing draft. regisseur checks it against `ticket.json` and the instance; its reason for a refusal (a used id, an unknown role, a state that isn't `draft` or `queued`) comes back as `422 {error, tool: "regisseur"}`. Answers `{ticket, state}` |
| `POST /api/schedules` | `{name, title, text, repo?, role?, cron, tz?, state, followed_by?}`: regisseur's viewer op `write-schedule`, a new schedule or all of an old one (its pause stays as it was; `paused` isn't taken here). regisseur checks it as `regisseur check` does; its reason for a refusal comes back as `422 {error, tool: "regisseur"}`. Answers `{schedule}` |
| `POST /api/schedules/:name/pause`, `/resume`, `/delete` | Body `{}`. regisseur's `pause-schedule`, `resume-schedule` and `delete-schedule`. `404` for a schedule it doesn't know; `409` with its words otherwise. All three, and `POST /api/schedules`, need the session token and the app's own origin, as every write |
| `POST /api/tickets/:id/queue`, `/discard` | Body `{}`. regisseur's `queue` (a draft becomes `queued`) and `discard` (a draft is deleted). `404` for a ticket it doesn't know; `409` with its words if the ticket isn't a draft |

### Every host's barre

With a pool ([pool.md](pool.md)) each host has its own barre and its own record, and the app reads
all of them: egress, the stream and the metrics' refusals take lines from every host.

- **Every host's barre is a Unix socket.** The home host's is the local viewer socket, as ever.
  **Another host's** is a socket too: its forwarder's, `/run/barre-remote/NAME.sock`. The app
  speaks the viewer protocol over it exactly as over the others; it runs no `ssh` and holds no SSH key.
  A `[[barre_hosts]]` table (`name`, `socket`) names each other host, and `home` the home host (the
  machine's hostname by default; Ansible sets both from `md_home_name`). With no `[[barre_hosts]]`
  nothing here is used.
- **Why a forwarder.** The unit promises no network but its own address and the tools' Unix sockets
  (`IPAddressDeny=any`), and a unit shouldn't hold an SSH key. An `ssh` inside it couldn't resolve
  the other host's name (the filter blocks DNS), and allowing addresses meant looking them up at
  deploy time, which a host whose address changed would fall out of. So the ssh moved out, as mime's
  relay keeps transport (SSH) apart from the service (sockets). The pool role makes, on the home
  host, a user `barre-remote` (in the viewers' group, which holds the one key: `/etc/machinesdancing/ssh/webapp`,
  0600) and a socket unit per remote host, `barre-remote-NAME.socket`, `Accept=yes`, owned by
  `barre-remote` and writable by the viewers' group (0660). Each connection starts
  `barre-remote-NAME@.service`: `ssh -T -F /dev/null -o BatchMode=yes … webapp@NAME` with its standard
  input and output on the connection, by **name**, resolved when it connects, to the forced command
  `barre viewer-proxy` on the remote host (unchanged there). The pinned `known_hosts` is by name only.
  No address is stored anywhere. (One socket unit per host, rather than one template `barre-remote@.socket`:
  with `Accept=yes` systemd names a connection's service after the socket's prefix and a counter, so a
  template service can't know which host its socket was for.)
- **The forwarder's sandbox** (`ansible/roles/pool/files/barre-remote-sandbox.conf`, which the
  host test also runs ssh under): no capabilities, no new privileges, `ProtectSystem=strict`,
  `ProtectHome`, `PrivateDevices`, the kernel protections, a system call filter as the web app's, and
  `AF_INET AF_UNIX` only. It has **no IP filter**: it must reach the remote host and resolve its name.
  The only writable path is the multiplexing directory.
- **One connection per request.** A `follow` is one long-lived connection, asked again with backoff
  (the stream's retry, doubled up to 30 s) when it drops, from the last id it saw. A request
  (`recent`, `log`) opens its own and closes it with the reply: `egress` counts a window in up to 40
  pages. Each connection is an ssh, so the services multiplex (`ControlMaster=auto`,
  `ControlPersist=60`, the sockets in `/run/barre-remote/ctl`, owned by `barre-remote`) and
  `KillMode=process` lets the master outlive the connection's ssh. A dead link ends by
  `ServerAliveInterval` (15 s) and the web app sees the connection close. Whether the master really
  survives its instance under `Accept=yes` is checked on the host after deploy; when it doesn't, ssh
  falls back to a handshake per connection and nothing else changes.
- **Reachable means the socket answers.** A host is unreachable when connecting to its socket or
  reading its reply fails, which includes the forwarder's ssh failing (the connection closes with
  no reply; the reason is in the journal of `barre-remote-NAME@*.service`).
- **Tagging and merging.** With more than one host every barre line carries `pool_host`, the host's
  name (the home host's too); with one, nothing is added. (Not `host`: a barre line's own `host` is
  the name the VM asked for.) `egress` merges the hosts' lines by their time, as the stream orders
  regisseur's and mime's; the stream sends each host's lines as they come; `egress?since=` counts
  all hosts' records and says which hosts each endpoint was reached from (`hosts`), with `through`
  the newest id read (ids are ULIDs, in time order whichever host made them). The stream's cursor
  has a part per host: `b=ID` is the home host's, `b:NAME=ID` another's.
- **A host that can't be reached** doesn't break a page. Its lines stop; egress and the metrics show
  what the others have, with no error and no toast; the connection is tried again with backoff. It
  is said in one place: `GET /api/tickets` adds `barre: {reachable, since, error}` to each host of
  `slots.hosts`, and the Dashboard's Agents card, with more than one host, has a line per host:
  its name, used of max, and reachable, or "unreachable since …" (regisseur's own look at the host
  counts too). With one host the card is as it was, and so is the egress table; with more, the
  table has a Host column.

### barre's lines and the instance's VMs

barre is shared: one process, with a log of every instance's VMs. Everything the app shows of it
is filtered to the VMs of the instance in the path: the `barre` lines of
`/api/i/<name>/stream` and of `egress` and `egress/stream`, and the refusals in `metrics` and
`history`.

A VM is an instance's when its record names it: regisseur lists it among its agents now (`ls`),
or its event record of the last 30 days (the window the metrics read) has an event for it, or its
mime's record has a line to or from `ROLE:VM`. The metrics keep that set as they fold the records, so a
stream tests a line against it as the line arrives, and the REST routes add what `ls` lists at the
moment. A request for the egress of a VM of another instance (`egress?vm=`) is `404`, as for one
that is nobody's.

**The gap.** A line for a VM that no instance has had shows in none of them: a VM booted by hand
(`jete` without regisseur) has no instance, and its egress is in barre's log and not in the app. A
stream decides on what it has folded so far, so the first line barre writes for a VM can come before
regisseur's `agent.spawned` is folded; regisseur writes that event before it attaches the VM, and the
app follows regisseur's record as it grows, so the lag is in milliseconds, but a line that loses it is
not sent again on that stream (a reload has it, through `egress`). Nothing is filtered on the
instance's behalf in barre: this is a view's rule, not a boundary. An instance's agents are kept
apart from another's by credentials and egress rules ([instances.md](instances.md#two-instances-on-one-host)),
not by what the app shows.

The three ticket writes pass regisseur's answer through and have the same token and Origin checks
as `answer` and `stop`. Each is one commit to the work repo by regisseur's App, saying it came from
the web app; the change comes back through `/api/stream` (the `ticket.state` event), so the
tickets view refetches and shows it without a reload.

`GET /api/tickets` also carries what the form needs, which regisseur's `ls` and `show` now give:
`choices` (`{roles: [{role, repos}]}`, the roles that deliver a pull request and the repos each
works on), each ticket's `repo` and `role`, and `text` of a ticket that hasn't started (a draft, a queued ticket, one finished without ever starting: the ticket page and Edit). Nothing else of a
ticket's text is sent.

A write's body is JSON (`Content-Type: application/json`), at most 160 KiB (`413` past it; a ticket's text may be 64 KiB, and JSON can double it), with no
field but the ones named (`400`).

The web app caches nothing beyond a short window; the tools are the truth. History is read from
the tools' records on start, so a restart of the app loses nothing.

## The views

**The instance picker.** With two or more instances on the host, the header has a small control
that lists them, plain text as the other header controls are (no help text, no icon). With one,
nothing is added, and the page looks as it did. The URL keeps the choice: pages live under
`/i/<name>/…` (`/i/acme/` is the graph, then `/i/acme/tickets` (the board),
`/i/acme/messages`, `/i/acme/messages/<id>` (a ticket's conversation; `/i/acme/tickets/<id>` redirects to it) and `/i/acme/dashboard`), and an address from before instances (`/tickets`) is replaced by the same
page under the first instance, the only one when there is one. Choosing another instance keeps the
page (tickets stay tickets) and drops what belongs to the one left: a conversation becomes the
other instance's Messages, and the graph's selected agent, the open conversation, the stream and
the unsent texts (kept per instance) are the instance's own, started afresh. An unknown name in the
address is replaced by the first instance's home. Each instance's page is its own tree, keyed by
its name, so nothing of one is on the screen when the other is.

1. **Messages.** (`/i/<name>/messages`, in the place of the Lead tab; `/lead` redirects to it. The tab is shown when
   the instance has a role that delivers `messages` or has rooms.) Left, the conversations: every
   ticket room the human is in and, for a lead ticket with no room (an instance without templates),
   its direct conversation. Each has the ticket's title and id, its role, when it last moved (a room's
   last post; a direct conversation has none until its ticket finishes or its agent parks) and
   "waiting for you" (an open question or proposal). Waiting first, then the most recent. Closed rooms
   of finished tickets, and finished leads' direct conversations, are left out; "Show closed (N)" shows them.
   Right, the selected conversation (`/i/<name>/messages/<ticket id>`): the ticket view's `Chat` and
   `useConversation`, with the box only where the human may post a `note` (and the answer box under a
   question only where it may post an `answer`), and the latest `propose-review` inline with its
   **Copy and open the pull request**. For a lead, its state line and the slot it holds. **New
   conversation** writes and queues a lead ticket (the form the Lead tab's start was) and selects its
   conversation; with several roles that deliver `messages`, it asks which. Stop stays the ticket
   page's. At phone width the list and the conversation are one at a time, with "← Messages" back.
   A lead is an agent like any other: it is in Tickets (no separate line) and the Graph, and its ticket
   page shows its conversation and, as the Lead tab did, "Tickets it proposed". Choosing another
   instance goes to its list.
2. **Dashboard.** Now: agents and slots, the queue, tickets in review, blocked tickets and their
   reasons, questions waiting for the human (the first thing on the page, with how long each has
   waited). Over time: throughput (tickets done per day), cycle time split into *agent time* (the
   turns) and *waiting for the human* (a question's time to its answer, review time), tokens and
   turns per ticket and per day against their budgets, blocked reasons, failed
   `ready-for-review`, and mime's refusals. Charts for the time series.
3. **Instance.** (A tab after Dashboard, `/i/<name>/instance`.) Read-only: what the instance's regisseur
   runs, as it loaded it, and at which commit. At the top the instance's name, "running" the short
   commit (linked to its tree on GitHub, when the instance repo is a GitHub one), when it loaded, and
   its warnings; a card per role (its App and what it delivers, repos with read or write, the allow
   list with each rule's credential by name, budget, parking, drafts, skills, and the instructions,
   closed, as text); channels (from, to, types); and the instance-wide `max_agents`, work repo and
   rules. A "view on GitHub" link for `instance.toml` and each role's file at the running commit.
   Beside an allowed name, what barre refused the role's VMs in the last 24 hours ("refused 12 in
   24h"), and "also refused" for names not on the list: from the egress counts, one request. A count
   is a role's only when every VM that reached the endpoint is one of its live agents', as `ls` says:
   a VM that is gone has no role, so its refusals aren't on the page. Editing is in the instance
   repo, which is reviewed like code; the repo's latest commit beside the running one waits for the
   checkout's update policy ([instances.md](instances.md)).
3. **Ticket view** (since C3 of [conversations.md](conversations.md) the conversation in Messages is this view; Tickets is the planning board, and `/i/<name>/tickets/<id>` redirects to `/i/<name>/messages/<id>`). A chat: the `task`, the agent's progress and questions, the human's answers
   inline with a box to answer an open question, reviews, conflicts and the checks (`not-ready`
   with its reason), each with its refs; the ticket's state changes and turns as a timeline beside
   it (newest first, capped in height with its own scroll), the pull request linked out. A stop button, with a confirmation. **Order**, one rule (in full in [conversations.md](conversations.md)): a conversation reads oldest at the top, opened at the newest, and stays put when scrolled up; every other list of moments is newest first.
   **A ticket with a room** (`ticket:<id>`, from R3, part 1; [rooms.md](rooms.md)) shows the room's
   posts in the chat, merged in time order with the system's direct messages to its agents (`task`,
   `review`, `conflict`, `not-ready`, `progress` from `system`), which keep their style; the other
   direct messages are the room's now. The answer box (an `answer` with `re` set to the open
   question) and the Ask box (a `note`) post to the room, and each shows only if mime lets the human
   post that type there (the room's `human.post`; none once it is closed). A question in the room
   counts as waiting like a direct one: the dashboard's count, "Waiting for you" and the markers
   (until regisseur's `waiting_for_human` says it, the app sets it from `/api/rooms`' `waiting`).
   The graph's side panel is the same conversation. A ticket without a room is unchanged.
   Under the chat, for a ticket with an agent that isn't finished, the **Ask box** (L2,
   [lead.md](lead.md#part-2-saying-something-to-an-agent)): the one **composer** every message box
   shares (the answer box, this one, and New conversation): a line that grows with the text (to about 8
   lines), a small button on it, a placeholder in place of a label; Enter sends, Shift+Enter is a new
   line, and on a touch device the button sends. A refusal is shown as the answer box's are and the
   text stays. The same box is under the Conversation in the graph's side panel. In the chat a
   `note` is the human's bubble, and a `reply` the agent's with a link, "↩ to your note", to the
   note it names.
   **The tickets view** (`/tickets`) also writes tickets (L1, [lead.md](lead.md#part-1-tickets-from-the-web-app)):
   a **New ticket** button opens a form with the id (suggested from the title: lowercase, dashes;
   it can be changed), the title, the text in Markdown with a preview beside it (a tab on a phone),
   and repo and role only when the instance has more than one. The fields are checked against
   `crates/regisseur/types/ticket.json`, imported at build time, and each problem is shown beside
   its field before anything is sent. **Save as draft** writes it; **Queue** first shows the file
   exactly as it will be written, front matter included, and queues on a second click. Above the
   queue, **Drafts** lists each draft (those written by hand in the work repo too) with **Queue**,
   **Edit** (the same form, filled in, the id fixed) and **Discard** (after a confirmation).
4. **Live graph**, the home page ([Look and feel](#look-and-feel)). React Flow: the human, `system` and the agents as nodes, messages as edges
   that pulse as they arrive and carry their counts; a refused message shown as such. Clicking an
   edge shows its messages; clicking a node, its ticket. It sits in a **frame of fixed size** (W4,
   part 6: the window's, never the agents'), with a **camera** that pans and zooms inside it; what
   needs the human is a line of counts above it and the list in the side panel (a phone has the list
   in a box of its own). Attached to the frame's bottom edge, **the time bar** (W4, part 5):
   the page is live, and the bar goes back to any moment of the last 24 hours (or a day picked, as
   far back as the records hold) to watch from there, like a live video with a rewind. Its right
   end is Live. The graph, its list and its summary follow the bar; the Tickets
   page, Now, Finished and the dashboard stay live. How it works is under [Milestones](#milestones)
   (*The time bar*).
5. **Egress.** Per VM, barre's decisions as they happen: allowed and refused, with names, ports
   and reasons, and bytes.
6. **Later:** a three.js view of the same graph, as a showcase (see [Look and feel](#look-and-feel)
   for when WebGL may take over the graph's drawing). Not part of the milestones; it changes
   nothing in the API.

The dashboard as laid out (#87; what each chart reads as is in the
[guide](../guides/web-app.md#reading-the-dashboard), not repeated here):

- It has its own tab and route, `/dashboard`, beside Tickets, so it isn't buried under the
  finished tickets. The finished list shows the last 5, with a way to show the rest.
- Every time on the page is UTC, as the dashboard's days are.
- The per-ticket budget charts' axes always reach 100%, so a small share looks small.
- Tokens counts input, output and cache written; cache reads, far larger, are apart behind a
  checkbox. The KPI and the chart agree.
- A day's budget is a mark, left off when it is far above the usage.
- The cycle-time axis is capped when one ticket would flatten the rest; the clipped ones are
  marked ▸.

Where the numbers come from:

| Number | From |
|---|---|
| Agents, slots, queue, states, blocked reasons | regisseur `ls` |
| Turns, tokens, durations, throughput, cycle time | the event record |
| Time waiting for the human | mime's record: a `question` to its `answer`, joined on the agent and ref |
| Failed `ready-for-review`, `not-ready` | the event record (the check) and mime's record |
| Refusals | mime's record (messages rejected, with reasons) and barre's log (connections refused) |

## W3: what each dashboard number is made of

Written before W3, from the code at the time (regisseur's `events.rs` and `serve.rs`, mime's
`store.rs` and `serve.rs`), not from a real record: nothing here has been measured on the host.
**The default range is the last 7 days** (the human's decision), changeable in the page. Names
below are the events' `event` field (regisseur) and the record lines' `type`, `outcome` and
`from` (mime). A ticket's events are found by their `ticket` field; mime's lines have no ticket
field, only `from`/`to` endpoints (`ROLE:VM`) and `refs`, so they are joined to a ticket through
the `vm` of its `agent.spawned` event ([open question 6](#open-questions)).

### What exists

regisseur's events carry `id`, `at`, `v`. Today's ones that matter here:

| Event | Fields | Written |
|---|---|---|
| `ticket.state` | `ticket`, `from`, `to`, and `why` (+`via: "viewer"` for a stop from the app) | every change regisseur makes |
| `ticket.state` (human's) | `ticket`, `from`, `to`, `by: "human"`, **no `why`** | the human queued, held or cancelled by editing the ticket file, and only when the ticket was already known |
| `agent.spawned` / `agent.removed` | `vm`, `ticket`, `role`, `repo` / `vm`, `ticket` | |
| `turn.started` | `vm`, `ticket`, `turn` | |
| `turn.ended` | `vm`, `ticket`, `role`, `turn`, `seconds`, `failed`, `tokens` (one number, null if the harness gave none), `usage` (the harness's own object, whole), `asked` (the question's id, if the turn ended in one), `ready` | |
| `message` | `type`, `from`, `message` (the mime id), `vm`, `ticket` | each message *to system*, with no body |
| `not-ready` | `ticket`, `vm`, `reason` | when regisseur's check of a `ready-for-review` fails |
| `agent.blocked` | `vm`, `ticket`, `reason` | |
| `review`, `conflict`, `branch.updated` | `ticket`, `vm`, `review`+`state` / `files` / `main` | |
| `error`, `ticket.invalid`, `work.behind` | | |

mime's record has one line per message, accepted or refused: `id`, `at`, `from`, `to`, `type`,
`refs`, `body`, `outcome` (`accepted`/`refused`), `reason` on a refusal, `via` on a message sent
through the viewer socket. A refused line has the sender's and recipient's names as given.

### Number by number

| Number | Made of | Missing today |
|---|---|---|
| **Agents, slots, queue, blocked now** | Not the record: `regisseur ls` (live state). | `ls` has `slots` and `queue`; the budgets' limits next to the spend and the VM ids are still to do ([regisseur additions](#regisseur-viewer-socket-an-event-record-and-a-few-more-fields)). |
| **Questions waiting, and for how long** | mime: `question` lines to `human`, `accepted`, from the ticket's agents, with no later `answer` from `human` that names it in `refs` (the rule of [W2](#milestones)). Age is now minus the line's `at`. | Nothing. Done in W2. |
| **Tickets in review, blocked, and why** | Now: `ls`. Over the range: `ticket.state` to `review`/`blocked`; `agent.blocked.reason`. | The reason of a ticket's block is in the work repo and `agent.blocked`, but a `blocked` set by regisseur's own checks (the budget) has a `why` of `"budget"` only, so budgets and agent blocks need `reason` text to be sorted into the **blocked reasons** chart; its categories have to be derived by matching the text. Add a `kind` field (`budget-turns`, `budget-tokens`, `turn-timeout`, `no-progress`, `other`) to `agent.blocked` and to the `ticket.state` into `blocked`. |
| **Throughput** (tickets done per day) | `ticket.state` with `to: "done"`, counted by the day of `at`, once per ticket (a reopened ticket that finishes twice counts at its last `done`, as `spent()` does). | Nothing for tickets regisseur moves. A ticket the human cancels or sets by hand has `by: "human"` and no `why`: counted correctly by `to`, but its reason is not shown. |
| **Cycle time** | From the ticket's first `ticket.state` to `in-flight` to its `done`. Split below. | **The start.** A ticket seen for the first time produces no event: the `queued` moment is `first_seen`, which regisseur keeps in its state file, not the record, and the human's first change has `from: null` and is skipped (`prev.is_some()`). Without it the clock can start only at `in-flight`, so time in the queue isn't counted. Fix: an event `ticket.seen` with its state, written when `first_seen` is set. |
| **Agent time** | Sum of `turn.ended.seconds` (always set, whole seconds) for the ticket. | A turn cut short by a regisseur restart has a `turn.started` and no `turn.ended`: it counts as zero, and the page says how many such turns it saw. |
| **Time waiting for the human** | A `question` to `human` (mime, accepted) to the `answer` that names it in `refs` or, with no refs, the first `answer` from `human` after it to that agent: the answer's `at` minus the question's. Questions still open count to now. Review time: `ticket.state` to `review` to the next change out of it (`in-flight` on changes requested, `done`, `cancelled`), and, finer, to the `review` event's `at` for the first review. | The question itself isn't in the event record (it goes to `human`, not `system`), only the `asked` id in `turn.ended`, so this needs both records. The join of an agent's question to its ticket is by VM id.  The time between a pull request opening and the human looking is review time, counted as the human's. |
| **Tokens per ticket and per day** | `turn.ended.tokens`, summed by ticket and by the day of `at`, against the budget's `tokens` (from `ls`, or from the role in the instance). | Input, output and cache separately: `usage` is the harness's object, kept whole and its shape is the harness's (the `claude` adapter has `input_tokens`, `output_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens`; another harness differs). The web app would parse it per harness. A normalised `tokens_in`/`out`/`cache` on `turn.ended` (as the [design](#regisseur-viewer-socket-an-event-record-and-a-few-more-fields) says) is not written yet. A turn that failed has `tokens: null`: spend is under-counted. The ticket's **budget** is not in the event: it comes from `ls` for live tickets only, so a finished ticket has no limit to chart against. Add the limits to `agent.spawned`. |
| **Turns per ticket and per day** | Count of `turn.ended` by `ticket`/day; `turn` is the running number. Against the budget's `turns`. | The same budget gap. |
| **Failed `ready-for-review`** | Event `not-ready` (the check failed, with `reason`) and, in mime, the `not-ready` message from `system` to the agent. | Two things send `not-ready`: the check (which writes the `not-ready` event) and the nudge when an agent ends a turn with no question and no `ready-for-review` (which writes no event of its own; it shows as `turn.ended` with `asked: null`, `ready: false`, followed by a mime `not-ready` line). The chart shows both as separate series, telling them apart by the following turn's `ready` and `asked`. Add a `not-ready` event with `kind: "nudge"` (the check's gets `kind: "check"`). `accepted` counts the `ready-for-review` that regisseur accepted: a `ticket.state` event from `in-flight` to `review` (not by the human editing the ticket), not the `message` events with `type: "ready-for-review"`, which also include the ones the check then refused. |
| **mime's refusals** | mime lines with `outcome: "refused"`, by day, `reason` and `from`. | Nothing in mime. Sender can be a name that doesn't exist (a refused line keeps the name given), so counts are by `reason`, not by ticket. |
| **barre's refusals** (connections) | barre's record: its lines with `decision: refuse`. | Only from the day barre began keeping a record: what came before is in the journal. A name asked in both `A` and `AAAA` is one refusal in the list (lines of one VM, name and reason within 2 s), but two lines in the day's count. |

### What is not there, in short

1. **Done.** A ticket's first appearance (the cycle time's start): `ticket.seen`.
2. **Done.** The budget limits with a ticket's events: on `agent.spawned`.
3. **Done.** `kind` on `agent.blocked`, on the `ticket.state` into `blocked` and on `not-ready`
   (which now has an event for the nudge), so the charts needn't match sentences.
4. **Done**, except for a failed turn's tokens, which the harness doesn't give. `tokens_in`,
   `tokens_out`, `tokens_cache_write` and `tokens_cache_read` in `turn.ended`.
5. **Done.** `why` and `by` on every `ticket.state`.
6. mime's `log` takes only `after` and `limit`: the filters by endpoint, ticket ref and type that
   the [design](#mime-viewer-socket-with-follow-and-one-write) promises aren't there. (`follow`
   is: mime serves it to any caller that isn't a VM, the viewer included, and `/api/stream` has
   used it since W1.) The dashboard works without the filters, at the cost below: it reads every
   line and filters itself.
7. **Done.** barre's durable log, for refusals over days: [barre's record](barre.md#the-record).

None is an obstacle to starting W3: with 1 to 5 missing the charts can be drawn from today's
events with the gaps marked, but "they agree with `regisseur ls` and mime's log" is only
checkable for the numbers made of events that exist.

### What reading the whole record on each request costs

Both services read the record the same way: a file per UTC day, `read_to_string` of each file
from the day of the starting id, every line parsed as JSON, those after `after` kept, at most
`limit` (10 000 at most, 1000 by default) per call. Nothing is indexed and a call keeps nothing
between calls: no filter, so a client that wants one type reads them all. regisseur's `spent()`
reads *all* the days from the first (it is used by `ls` for the finished tickets), which grows
without bound. Sizes below are estimates from the shapes above, not measurements; check them
on the host record before relying on them:

- an event is about 250 bytes (`message`, `ticket.state`) to 600 (`turn.ended` with `usage`);
  a mime line is about 300 bytes plus the body, up to the body limit.
- a ticket of 20 turns is about 20×(started + ended + a few messages) = 80 events, 30 KB.
  At 10 tickets a day: 300 KB a day, 2 MB for 7 days, 9 MB for 30 days in regisseur; mime's
  record is of the same order.

Reading and parsing 2 MB of JSON lines takes some tens of milliseconds, a month of it some
hundreds, on one core, and the whole file is held in memory by `read_to_string`, a day at a
time. That's fine for a person looking at a page now and then. It is not fine for a page that
polls, for a second user, or for the `spent()` call as the record grows over a year. The
number to watch is not the size on disk but the **calls**: a naive `GET /api/metrics` is 2 sockets
× pages of 10 000 lines (a week at 10 tickets a day is about 7 000 events, so one page, but a
busy week is several) × a parse of the whole range, each time.

So the web app does what [The API](#the-api) already says, and no more than that:

1. **Build once, then follow.** On start it reads the range's events (7 days) from both records
   in pages, folds them into per-ticket and per-day aggregates in memory, and keeps `last_id` of
   each. The SSE feed (`follow`) then updates the aggregates. `GET /api/metrics` reads the
   aggregates, not the files, and costs nothing per request. A restart rebuilds in the time above.
2. **The range is a start id.** A range of 7 days is a ULID made from the time (the id carries
   it), so the days before it aren't opened. A longer range asks for more pages, not for a
   different design.
3. **Page with `limit`, not for all.** Use `events` and `log` in pages of 1000 until a page is
   short; don't ask for 10 000 in one reply on a large record.
4. **Don't change the writers' formats for this.** An index or a summary file written by regisseur
   would be state of its own that matters (the principle in [What it is](#scope));
   if the rebuild on start gets slow (it would take a record of some hundreds of MB), the answer
   is a retention policy and a rollup by day in regisseur, as a separate decision for the human.
5. `spent()` should stop reading the whole record once the aggregates exist: it is regisseur's,
   not the web app's, so it is noted here only as the one place where the cost grows without
   bound.

## Look and feel

The direction, from the review: not another monitoring dashboard but **a window into a living
autonomous system**: a dark, cinematic control room, readable first. It is a design constraint
like the others, so it is decided here and checked in the milestones.

- **The graph is the centrepiece.** The live graph ([view 3](#the-views)) is the home page, not a
  tab. Agents, tickets, the human and `system` are nodes; messages are particles that travel along
  the edges, and an edge's weight and glow follow its recent traffic. Nodes show their state (the
  ticket's states and the agent's turn) by shape and light, not by a label alone. Selecting
  anything opens its ticket, its messages or its egress beside the graph, without leaving it. It
  starts on React Flow with custom nodes and edges drawn for it; a canvas or WebGL layer
  (three.js) can take over the drawing if the number of messages needs it, without changing the
  data it is given.
- **Hierarchy by what needs the human.** Four things are always distinguishable at a glance, in
  this order: a **question waiting** for the human (the strongest light, and it stays until
  answered, with how long it has waited); a **blocked** ticket; a **security decision** (a refused
  connection, a refused message, a failed check), which flashes where it happened and leaves a
  mark in the feed; then **active** agents; and the quiet rest. Anything that wants the human
  must not need hunting for.
- **Atmosphere.** A dark base with depth: layered panels, soft light from active elements, a
  restrained glow, texture in the background (a faint grid or noise), a small palette of accent
  colours with one meaning each (needs the human, blocked, refused, active, allowed). Built with
  CSS and SVG or canvas, from files in the binary: no remote images, fonts or shaders, so the CSP
  stays as it is.
- **Motion carries meaning.** A message travels from sender to recipient; a state change
  transitions the node; a new agent appears where it is spawned, and a removed one fades; a
  refusal stops at the edge it was refused on. Motion that means nothing isn't added. Motion is
  driven by the same events as the rest of the page, so they can't disagree.
- **Readable first.** Text keeps contrast of at least 4.5:1 against its background, whatever the
  glow. Colour is never the only signal: state also has shape, icon or text. The graph's content
  is also a list, which a keyboard and a screen reader can use. `prefers-reduced-motion` turns the
  travelling and pulsing into plain state changes. The dense views (ticket, egress, dashboard) are
  tables and charts first, with the atmosphere around them, not through them.
- **Light on the machine.** It runs in the human's browser, always open. A frame budget (the
  graph at 60 frames per second with the busiest day's traffic on a laptop), a limit on particles
  and a pause when the tab is hidden; effects fall back to flat when the budget is missed.
- **Agent content is still text.** Nothing an agent writes reaches the graph as markup or as a
  style: names, labels and messages are drawn as text, as in [What it shows](#what-it-shows).

The visual language (palette, type, node and edge shapes, motion rules) is written as a short
style guide with the first screens, and kept in the repo with the front end, so later views
extend it and don't invent their own. Fonts and any textures are open-licensed files in the
binary, with their licenses listed with the libraries'.

### Colour is for meaning; avatars say who

Colour in the app means one thing each: the status accents (`accents` in `web/src/style/tokens.ts`)
are the only saturated colours (amber needs the human, violet is blocked, red is a refusal, cyan is
an agent working, green is allowed or done). **Roles have no colour**: a role's name is in the
normal text colours everywhere. Who wrote what is told by a generated **avatar**
(`web/src/avatar.ts`, drawn as inline SVG with `shape-rendering="crispEdges"`, nothing fetched).

- **Pattern:** a 5×5 grid mirrored left to right (15 bits: columns 0 to 2, column 2 the middle) in a
  7×7 cell grid with a one-cell margin, GitHub-identicon style. It is seeded (FNV-1a) from the
  **ticket id**, never the VM id, so an agent keeps its avatar across restarts and parking.
- **Shape:** agents are rounded squares (corner radius 22% of the size); the human is a circle with
  a neutral person glyph; the system has no avatar.
- **Look by delivery, never by name:** a role that delivers pull requests has the neutral tile and
  one of eight muted inks (`avatarInks`, chosen by the hash; they avoid the status hues). A role that
  delivers messages (a lead) has a coloured tile and a light pattern, one of three pairs
  (`leadTiles`), two colours and no frame.
- **Where:** only in Messages: in its own column to the left of each agent's bubble in the thread
  (26 px with an 8 px gap, 20 px and 6 px on a phone; top-aligned with the bubble), one per run of
  messages from the same agent (the next bubbles keep the column, empty; another sender or an event
  line ends a run), on the conversation list rows (28 px) and in the room's
  members line (18 px), where the human's circle is too. Not on Graph nodes, the timeline, event
  lines or the human's own bubbles (on the right, which already says "you").
- **Bubbles:** only the human's bubble is tinted (`humanBubble`, on the right); agents' bubbles are
  the neutral panel, and a waiting question keeps its amber glow.

Tests hold it: each ink keeps 4.5:1 on the worker tile, and stays apart from every accent (ΔE 6.5
or more in OKLab×100; the eight inks reach 6.9, and no bright ink can be 15 from all five accents:
what keeps an avatar from reading as a status is its form), the same ticket id always gives the same avatar and different ids different patterns,
leads get a two-colour tile and workers the neutral one, the human is a circle, and the human's
bubble is tinted and the agents' aren't.

## Security

The web app is the one tool that takes requests from a browser, and its user is the human: anyone
who reaches it acts as the human, so access to it is as sensitive as the human's GitHub account.
Against that:

### Who can reach it

- It listens on **one configured address** (`listen = "100.x.y.z:8080"`, in the host's configuration file that Ansible writes, not in the instance), the
  tailnet's on the host. Not on `0.0.0.0`, not on the LAN. It may be `127.0.0.1`, for reaching it only through an
  SSH tunnel (`ssh -L 8080:127.0.0.1:8080 HOST`); no µVM can reach the host's loopback, since barre
  refuses a name that resolves there. At start it refuses
  an address that is other loopback (`::1`, the rest of `127.0.0.0/8`), unspecified, in jete's µVM range (`10.200.0.0/16`) or not
  assigned to the host. It works the same on any private network; Tailscale is how the host
  happens to provide one, and the app reads no Tailscale header.
- **No µVM can reach it.** Every µVM's traffic is handed to barre's port on its own `.1` by jete's
  firewall (an `nftables` redirect), where barre decides by *name*; the host's input chain lets
  in only that port, and nothing is forwarded to the host's other addresses
  ([jete.md](jete.md), M2). A µVM that connects to the tailnet address is redirected to barre,
  which has no rule for it and refuses it. A µVM given `--host-port` or `--allow` rules by hand
  reaches only what they name, and none names the web app. A test on the host checks it from a
  µVM: a connection to the listening address and port fails, with barre's refusal in its log. It
  stays true as long as no instance allows that address: regisseur and barre don't, and the
  design of any role that did would have to say so.
- The app is not encrypted by itself. The tailnet is, in transit; on another private network, TLS
  in front of it (a certificate the human installs) is [later](#later).

### What a browser can do

The human's browser is inside the network even when a website isn't, so a web page, an
extension or a rebinding DNS name can send requests to the app as the human. Every request
passes one function first:

- **Host** must be one of the configured names (the listening address, and a name if the human
  gives one). A request with any other `Host` is refused: this ends DNS rebinding.
- **Origin** must be the app's own origin, on every request that has one, and on every
  non-`GET` it must be present. A cross-site `POST` is refused: this ends CSRF from other sites.
- **A CSRF token** on every write. `GET /api/session` returns a random token, bound to a secret
  the process makes at start; the SPA keeps it in memory and sends it in a header on `POST`s. A
  cross-origin page can't read the response (no CORS headers are sent, ever), so it can't have a
  token. The token also expires, and a restart invalidates it.
- **No cookies.** Nothing the browser sends on its own carries authority.
- **A strict CSP**: `default-src 'self'`, no inline script or style (the build emits hashed
  files), `frame-ancestors 'none'`, `base-uri 'none'`, `form-action 'none'`, plus
  `X-Content-Type-Options` and `Referrer-Policy: no-referrer`. Nothing is loaded from elsewhere,
  so the CSP has no exceptions.
- **Writes are narrow.** `answer` carries a ticket, the question it answers and the text; the
  server looks the question up in the record and refuses an answer to a message that isn't an
  open question. `stop` carries a ticket and goes to regisseur, which does what it does for the
  human's `cancelled`. The tools check them again: mime applies the channels and the schema, and
  regisseur its rules.

### What it shows

What agents write is untrusted: messages, ticket text, pull request titles, the names in barre's
log (principle 11 applies to what the human reads, too). The SPA renders every such string as
text, or as Markdown through a renderer that doesn't pass HTML and only links `https:` URLs; it
uses no `dangerouslySetInnerHTML`. A name or a message that carries markup is shown as characters.

### What it holds, and what it records

It holds no credential: no GitHub token, no model token, no key of barre's. Its process can talk
to three sockets whose operations are each tool's short list, and nothing else. A compromise of
the web app is the power to read the record, to answer questions and to stop tickets, which is
what the human's browser has; it isn't root, a merge or a way out of a µVM. A merge needs the
human on GitHub (principle 8).

Every action through it is recorded where the tool records everything: an answer is a message in
mime's record, from `human`, with `via: "viewer"` (principle 16); a stop is a state change in
regisseur's event record and a commit to the work repo by regisseur's App, its message saying
"stopped by the human, from the web app", with `"via": "viewer"` in its `ticket.state` event (principle 9). The web app
keeps no separate log of what it did, except a line per request in the journal. An answer sent
by an attacker who reached the app can't be told from the human's own, which is why reach is the
boundary, and why identity is the first thing [later](#later).

## Running it

Like the others: a static binary built on the Mac (the front end through Node there), installed
on the host by Ansible (`scripts/install-webapp`), and `webapp serve` as a systemd service under
its own user.

- The user `webapp` is in the group that owns each viewer socket, and nothing else. The service
  has no network but its listening address, the clients' range and the Unix sockets:
  `IPAddressDeny=any`, `IPAddressAllow=` that address and the clients' range (`webapp_client_ranges`,
  the tailnet's `100.64.0.0/10` by default), `RestrictAddressFamilies=AF_INET AF_UNIX`, a read-only
  filesystem and no writable paths but a run directory, no new privileges and a system call
  filter, as barre and mime have. The clients' range is there because systemd filters a unit's
  packets by their other end: with only the listening address allowed, the browser's own packets
  (source and destination both) would be dropped. The µVM network (`10.200.0.0/16`) is never let
  in, whatever range is set: an allow wins over a deny in systemd, so the role refuses a range
  that reaches it, and `webapp` itself drops a connection from it.
- Its configuration is the listening address, the allowed host names, barre's socket path and an
  `[[instances]]` table for each instance (`name`, `regisseur_socket`, `mime_socket`), in a file
  Ansible writes (with a second host, also `home` and a `[[barre_hosts]]` entry (`name`, `socket`)
  for each other host: [Every host's barre](#every-hosts-barre)), one entry per `md_instance_list` entry with the sockets at
  `/run/regisseur/<name>/viewer.sock` and `/run/mime/<name>/viewer.sock`. It reads no instance. The names are
  checked as the `instances` role checks them (lowercase letters, digits and dashes, none of the
  tools' own file names), and two entries with one name are refused at start. A file written
  before several instances, with `regisseur_socket` and `mime_socket` at the top, still loads, as one
  instance named after the directory of its sockets, until the role rewrites it.
- It starts after the tools, but doesn't need them: with a socket missing, its views for that
  tool say so and retry, and the others keep working.
- The front end is built from a lock file with `npm ci --ignore-scripts`, with few dependencies
  (the libraries named under [Decisions](#decisions) and their own), and the build checks their
  licenses. Each library's current version and its MIT license are checked when the front end is
  started (W1), not assumed: the designer's knowledge is not a check. A library that isn't MIT, or
  isn't maintained, is replaced. Recharts is preferred to Tremor, which is built on it and adds a
  dependency for components we write ourselves.

## Milestones

| | Goal | Done when |
|---|---|---|
| W0 | The tools can be watched | regisseur's event record and viewer socket, mime's viewer socket (with `follow` and `send` of `answer` as `human` only) and barre's viewer socket exist, each tested with a plain client as `webapp`: an allowed operation works, anything else is refused, and an answer arrives in the agent's inbox, recorded with `via: "viewer"` and from `human` whatever the request says. regisseur's record holds a real ticket's turns, tokens and state changes. |
| W1 (done) | Read-only, live | `webapp` on the host, reached from the human's laptop over the tailnet, shows the tickets, a ticket's conversation and the live stream while a real ticket runs. A request with a wrong `Host` or `Origin` is refused. Run from a µVM, a connection to its address fails, with barre's refusal in the log. The libraries are checked: versions and licenses listed in the repo. |
| W2 (done) | Answer and stop | On a real ticket the agent asks a question; the human sees it first on the dashboard, answers it in the ticket view, and the agent continues. The human stops another ticket from the app. A `POST` without the CSRF token, or from another origin, is refused. Both are in the records: the answer from `human` with `via: "viewer"`, the stop as a commit by regisseur's App saying "stopped by the human". |
| W3 (done) | The dashboard | The dashboard shows the KPIs and time charts of [The views](#the-views), computed from the records, including the split of cycle time into the agent's and the human's, and they agree with `regisseur ls` and mime's log on a day of real tickets. |
| W4 (done) | The graph and the timeline | The live graph is the home page and shows a real ticket's messages travelling as they happen, a refusal included, stopping where it was refused; a question waiting, a blocked ticket and a refusal are each unmistakable at a glance, in that order of weight; each ticket has its timeline. It holds its frame budget on a laptop with a day's traffic replayed, reads with `prefers-reduced-motion` on, and the style guide is in the repo. |

W4 is done, on 30 November 2026. Its parts: a replay of a day's traffic in the front end, a
generated day, `GET /api/history`, and the choice of how the graph is drawn (part 1); each ticket's
timeline, `GET /api/tickets/:id/events` (part 2); the live graph as the home page (part 3); the
motion of the graph (part 4); the time bar, which puts a control on the replay (part 5); a steady
frame, a camera and some cinema (part 6); each part is below. How each part of the done-when was
met:

- *Messages travelling, a refusal stopping where it was refused:* on the real ticket `w4-steady`, on
  2026-11-30, the agent's first `ready-for-review` (18:17:40Z) was refused by mime (`head` missing,
  `commit` not allowed). It was drawn stopping on its edge to `system` and was listed in Needs you.
  The second, two seconds later, was accepted and the ticket went to review.
- *A question, a block and a refusal, unmistakable in that order:* checked by the human on their
  laptop, live and in replay.
- *Each ticket has its timeline:* `/tickets/:id`, from part 2 (#89).
- *The frame budget with a day replayed, in Chrome on a Mac* (`measure.mjs`, 140 tickets, 720×, 30 s):
  60 fps at 1×, the camera still or moving, at full quality. At 4× CPU throttle 56.8–57.1 fps, 4.8–5.3 %
  of frames dropped, with the lite stage on about two thirds of the time. Seeking dropped 0.2–0.3 % at
  1× and 2.6–3.4 % at 4×. Nothing on the page moves during a replay: the counts line, the frame, the
  time bar and the panel each kept one rectangle in all three scenarios, at 1280 and at 400 wide.
- *Reduced motion:* checked by the human, and by the motion tests.
- *The style guide is in the repo:* [web/STYLE.md](../../web/STYLE.md).

One bug was found by the review and fixed at the end: in a replay some agents were drawn as a box
with no name and no state. The motion layer draws the old state's body fading out over the scene
when an agent changes state, and that body, opaque at first, covered the scene's text under it. The
layer now draws the label again over it (`label` in `graphDraw.ts`). The test draws the scene and the
layer through the generated day at 140 tickets, at the three detail levels, with motion and without
(where there is no fade), and wants the label of every node that is changing state; it fails on the
old code.

- **The graph's motion** (`graph.ts`, `graphDraw.ts`, `components/GraphCanvas.tsx`; the numbers are in
  the pull request). Each mime line is a particle from its sender to its recipient on their edge,
  for a second. An edge's glow follows its recent traffic. A refused message stops at 80 % of its edge
  and stays as the `✕` mark; barre's refusal does the same on the egress edge and a failed check is
  the disc on the node. A node's change of state fades, a new agent gets a ring and a removed one
  fades; nothing else moves. With `prefers-reduced-motion` a message only bumps the count, a refusal
  is its mark and states change at once. At most 80 messages are in flight (the oldest is dropped,
  counts are kept apart); the tab hidden draws nothing; if frames are missed the graph draws flat
  (no glow, no dots, counts only), says so on the page and comes back when there's room. The moving
  things are on a canvas layer over the scene, so a frame of motion doesn't redraw the scene. A line
  naming an agent the graph hasn't been told about adds its node, its ticket unknown until a line
  names it, so a day with only mime lines (2026-11-28) still draws its agents. The rules, with the
  durations, are in [web/STYLE.md](../../web/STYLE.md#motion).

- **A steady frame, a camera and some cinema** (part 6: `camera.ts`, `graphDraw.ts`,
  `components/GraphCanvas.tsx`, `GraphPage.tsx`, `TimeBar.tsx`; the numbers are in the pull request).
  Two things made the page jump in a replay: "Needs you" above the graph grew and shrank, and the
  graph's height followed its agents, so the time bar moved. Now nothing on the page depends on what
  is in it. **Needs you** is the side panel's content when nothing is selected (a selection has a
  way back, and Escape); above the graph stays one line of counts of a fixed height, each a button
  that opens the list at its kind; a phone has the list in a scrolling box of fixed height under
  it. **The frame** is `clamp(420px, 62vh, 760px)` high and as wide as its column, and **the time
  bar** is attached to its bottom edge with a fixed-height row of controls. **The camera** is
  `{x, y, zoom}` kept in the store for the life of the page: drag pans (after 4 px; before that it is
  a click), a pinch or Ctrl/⌘ and the wheel zoom at the pointer (a plain wheel scrolls the page),
  `+`, `-`, `0`, Shift and the arrows from the keyboard (the arrows alone keep moving the focus between
  nodes), a Fit button and the zoom shown, bounded 8 % to 200 %. Everything is drawn at the camera's
  scale on each draw (vector, so crisp; only the soft glow sprites are scaled), and hit testing
  follows it. Detail follows zoom: below 50 % a dot (with its glyph if it needs the human), to 95 %
  its name, then the whole node. Fit never goes below 50 %: what doesn't fit is marked on the
  frame's edges (`+12 below`, which a click eases to), and the page's first list places the agents
  that need the human first so Fit shows them first. The grid's columns are chosen from the number of agents and the frame's shape (with a 15% margin before they change, and agents easing to their new places), so Fit fills the frame with the hubs around it. **Follow** (on in a replay, off live) eases the
  camera toward the agents the latest lines name; a pan or zoom of the human turns it off and Fit turns
  the default back on. The cinematic touches are on the canvas, in the accents: the camera eases,
  nodes have a shadow and (for what needs you) a light, the background grid moves at half the pace
  of the nodes, messages leave a fading trail (a refused one's stops where it stops), and what
  needs the human pulses slowly (a question more than blocked, more than a refusal). With
  `prefers-reduced-motion` the camera jumps and there is no pulse, no trail and no parallax, while
  the glow and shadow stay; under about 54 fps the page drops the trails and the pulse first ("lite"), and the flat fallback below about 28 fps drops the rest. The rules are in
  [web/STYLE.md](../../web/STYLE.md#the-frame-and-the-camera).

- **The live graph** (`web/src/graph.ts`, `graphDraw.ts`, `components/GraphPage.tsx`). The tickets
  page moved to `/tickets`; `/` is the graph. One store, `GraphStore`, is fed the same
  `{source, id, event}` lines whether they come from `/api/stream` or
  from `?replay=`; it keeps the agents, the edges' recent counts, what's waiting and what was
  refused. Nodes are the human, `system`, barre (the egress end of the edges) and one per agent,
  which carries its ticket's id; edges are the agent's channels to the human and to `system`, and
  its egress. An agent has a place for as long as it exists (the lowest free one when it
  appears), so the layout doesn't move between updates. The state is shape and light and a glyph
  with a word ([the style guide](../../web/STYLE.md#the-graph)); what needs the human is
  listed first and in order (a question waiting, with how long it has waited; a blocked ticket; a
  refusal, marked on its edge or node). Selecting a node or edge, by pointer or by
  keyboard (arrows and Enter on the canvas, or the buttons of the list), opens a summary of it in
  the pane beside it (see *Three levels* below). The same content is an accessible list in the DOM;
  the canvas draws ids as text only. In a replay the summary's ticket, messages, timeline and egress
  come from the replay's lines, never from the instance, and the live stream isn't opened. The
  canvas redraws when something changed, not on every frame, and not while the tab is hidden; at
  phone width the list comes first and the drawing is behind a button. Measuring on the real page
  is `node spike/measure.mjs --app` (`?replay=generated&tickets=140&from=13&perf=SECONDS`).

- **Three levels of attention** (`components/GraphPage.tsx`, `summary.ts`). The home page holds
  still unless something needs the human, and reading is a step they choose.
  **Glance** (nothing selected): the graph and its list on the left; on the right *Needs you*, the
  pane's full height and sticky, or one quiet line when nothing is waiting. There is no global
  feed of everything on the page; the time bar's Marks (questions,
  blocks, refusals) are how to jump in the past. **Check** (something selected): the selection takes
  the whole right pane (on a phone, the place of Needs you under the graph) with "← Needs you", and
  says what it is in a few lines. An agent: its ticket's title (linked), role, state and host (when
  there is more than one), what it is doing now, its last three Timeline events (the ticket page's
  own rows, newest first like Recent), what it waits on with the actions that exist for it (answer, ask), and "Open ticket →".
  An edge to a hub: the message count, the last message's type and time. barre, or an agent's
  egress edge: one table from the start: the window chips (1 h, 24 h, 7 d; 24 h at first), one
  line of totals for that window ("N connections · M refused"), and the top five endpoints with a
  sparkline, connections, refused and last seen each; "Show all N endpoints" expands the same table
  in place. Totals and rows are one count. On a phone the sparkline sits under the name. The human and `system` hubs: a line and the count of
  messages since the page opened. **Read** is the ticket's page, with its Timeline.
  *Moving*: another node or edge switches the summary directly. The selection is in the address
  (`?sel=agent:<vm>`, `?sel=edge:<vm>:<hub>`, `?sel=hub:<name>`): opening from nothing pushes an
  entry and switching replaces it, so Back is one step to Needs you, a reload keeps the summary and
  a link opens it. The back button reads "← Needs you · N" for the N items that joined Needs you
  since the summary opened.

- **The time bar** (`web/src/timebar.ts`, `components/TimeBar.tsx`; replaces #90's "replay by URL
  only, no control on the page"). **Decision:** the page is live by default and the human goes back
  with a bar under the graph, not by an address; the URL parameters stay (for `web/spike/measure.mjs`
  and for links) and a page opened with `?replay=` has no bar. The bar covers the last 24 hours, or
  one UTC day picked (the date field has no lower bound: the page doesn't know how far the records
  go, so a day with nothing recorded says so). Its right end is **Live**: the default, always 1×, with
  no speed control. A click or a drag anywhere left of it goes to that moment and lands **paused** (the human presses
  Play; a bar that was already playing keeps playing from the new moment), as does picking a day;
  play, pause, the speed (1×, 10×, 60×, 600×) and a **Go live** button (▶|, beside Play, disabled when live) sit in
  the controls row, which keeps its height live or not; playback
  that catches up with now goes live by itself. Keyboard: arrows step a minute (Shift ten), Page
  Up/Down an hour, Home the start, End live. The moment watched is on the bar and in a banner, in
  UTC, and the page says it isn't live. Playback runs in proportion to time: nothing is skipped, a
  quiet stretch takes as long as it takes at the chosen speed (two hours at 1×, 12 s at 600×), and
  reaching now goes live as always. While playing, the playhead's position (and the trend before it) is
  computed on every animation frame from the playback clock (`TravelState.play`: the moment, when, the
  speed; `playheadAt`) and set as a transform, with no React render, also under
  `prefers-reduced-motion`; React state, the words and `aria-valuetext` update at most four times a
  second, and the graph gets the moment through `watch` as before.
  Questions, blocks and refusals are ticks on the bar in their accents and glyphs (ticks within 14 px
  are one tick with a count, in the heaviest kind), the hours are labelled every 3 h UTC, and a list of
  buttons beside it reaches them by keyboard; a click goes to 10 seconds before it. "Live" is said
  once, by the button at the right end.
  *The trend*: behind the marks, a faint area says where the day was busy, as a video player's "most
  replayed" does: how many agents were present at each moment of the bar's window, normalised to the
  window's highest count (the full height, though only 65 % of the 48 px track; none if there were
  no agents), in `muted` at low opacity and never an accent, with the words "Up to N agents at once"
  under the bar for a screen reader. **Decision:** the count is not a second implementation of who is
  present: `web/src/trend.ts` feeds the day's lines (the ones `GET /api/history` already gave the bar)
  to a headless `GraphStore` (no canvas, no motion) and reads `nodes.size` at each minute, so the curve
  and the graph agree by construction (spawned and not removed, and the ones known from lines only
  until they go quiet). One value per minute is kept (mean, and the most at once); the component makes
  columns of 4 px from them for its width and smooths over three, so the bucket follows the bar's width
  in pixels while the stored data doesn't. Built in tasks of `BUDGET_MS`; live, new lines are fed to
  the same builder (not rebuilt) and published at most four times a second.
  *What follows the bar*: the graph, its list and the summary; the
  rest stays live. *Seeking* is `Travel` (`timebar.ts`): going to a moment resets the graph and
  applies that day's lines up to it at once, in tasks of at most 8 ms so the page can draw between
  them and a forward move within a day applies only the
  lines in between; the newest seek abandons the one before. While the pointer drags, only the playhead moves; the lines
  are applied when it has been still for 120 ms or lets go. A day is fetched once from
  `/api/history` and kept while the page is open, at most 3 days (the least recently used goes
  first; today's is fetched again when it is older than 30 s and the moment is after it was
  fetched). Going back across midnight fetches the day before; playing past midnight fetches the
  next. Going live resets the graph, reopens `/api/stream` and asks the
  instance's list again. While the human drags, `graph.still` is on: nothing travels, states just
  change; with `prefers-reduced-motion` the bar works the same (it has no motion of its own). The
  bar's marks come from the same days (the last 24 hours' are fetched a moment after the page
  opens, and again every 5 minutes while live, with live lines added as they arrive). Measured in
  node on the generated day (applying a day's lines up to a moment from scratch, which is the worst
  seek): 3 762 lines (70 tickets) 1 to 7 ms, 7 719 (140) up to 11 ms, 14 851 (280) up to 25 ms; a
  50 000-line day would be about 85 ms over ten 8 ms tasks. (The reviewer's run in Chrome, 140 tickets,
  4× throttle, before the pause-to-apply change: 35 % dropped at 4×, 4 % at 1×; the numbers after it
  are in the pull request.)
  An agent known only from lines (no `agent.spawned` in the record, as on 2026-11-29) is dropped when
  no line has named it for 30 minutes of the time watched, and comes back if one does. The browser's frames while dragging
  across a busy day are `node spike/measure.mjs --seek`.
- **Replay.** `?replay=generated` or `?replay=YYYY-MM-DD`, with `&speed=N`: a second source of the
  lines `/api/stream` sends (`{source, id, event}`, the cursor as the SSE `id`), played with their
  original spacing divided by the speed, through the handlers the live stream has (`web/src/replay.ts`). No
  control, nothing written, no live stream opened, and the page says it is a replay. A real day is
  `GET /api/history`; the generated one is `web/scripts/generate-day.ts`, seeded and made up (no
  instance's names or text), with up to 35 agents at once. Barre's refusals are played as `barre`
  events, as `/api/stream` sends barre's lines.
- **One stream per browser** (`web/src/shared.ts`). Over plain HTTP/1.1 a browser allows 6
  connections to a server, and each tab used to hold two streams for good, so a third tab's
  fetches queued for ever. Now a tab holds none of its own: the tabs of a browser take the Web
  Lock `machinesdancing-stream:/api/i/<name>/stream` (`navigator.locks`; the name of the lock, and of
  the channel, includes the instance, so two tabs on two instances each follow their own stream), and the one that has it follows `/api/i/<name>/stream`
  (barre's lines come on it as `barre` events, so that is the only stream) and posts every event
  and the connection's state on a `BroadcastChannel` of the same name; the others show what it
  posts, "live" included. The lock goes with the tab that holds it, closed or crashed; the next
  tab in the queue gets it and follows with `Last-Event-ID` set to the last event id it saw, so the
  server sends what came between, and a tab skips an id it has shown. A tab that opens later says
  `hello` and the holder answers with the events it has had (up to 20 000), so the tab starts as
  one that had been there; events that arrive before the answer wait for it (1.5 s at most, for the
  case of no holder yet). Replay and time travel are each tab's own: they read `/api/history` and
  feed that tab's graph, and going live joins the shared stream again. Without `navigator.locks` or
  `BroadcastChannel` a tab follows on its own. The CSP is unchanged (no worker, no script from
  elsewhere), and the server's checks on the stream are the same. Test:
  `web/scripts/one-stream.test.ts` (6 tabs, then the holder closed).
  `/api/egress/stream` stays for the command line; the page doesn't use it.
- **The graph is drawn on a canvas** (open question 9, closed). Both drawings were built as spikes
  (`web/spike/`) on the same model, fed the generated day through the replay, and measured in a
  production build in headless Chromium with the main thread throttled 4× to stand for a laptop:

  | Scale (tickets / agents at the end) | Window, speed | React Flow: fps, dropped | Canvas: fps, dropped |
  |---|---|---|---|
  | 70 / 32 | busiest hour, 720× | 55 to 56 fps, 7 to 8 % | 60 fps, 0 to 0.3 % |
  | 140 / 67 | busiest hour, 720× | 43 to 53 fps, 12 to 28 % | 60 fps, 0 to 0.8 % |
  | 140 / 51 | 13:00 to 16:00, 1800× | 49 to 53 fps, 11 to 18 % | 60 fps, 0 % |
  | 280 / 139 | busiest hour, 720× | 23 to 46 fps, 23 to 61 % | 41 to 42 fps, 30 to 32 % |

  Unthrottled, both held 60 fps at the first scale. Throttled, canvas held 60 fps (one long task, at the start) up to 67 agents at once on the slowed machine; React Flow dropped
  frames from the first scale on, with long tasks (the numbers per run are in `web/spike/results.jsonl`).
  React Flow already drops 7 to 8 % of frames at the generated day's own scale (32 agents at once,
  16 times the instance's slots). The canvas drops frames only at four times that (139 agents), and
  its spike redraws the whole scene every frame, which the graph can improve on (a static layer,
  dirty rectangles) when it needs to. The decision is the canvas, drawn by
  our own code, with the DOM for what must be text and be reached by keyboard (the question
  waiting, the ticket's side panel): `@xyflow/react` is not shipped, and stays a build-only dev
  dependency for the spike. The libraries are listed in `web/LICENSES.md`.

W3 is done: the human checked its done-when on the host. It was built in two pull requests: the events in regisseur
(#84), then the dashboard. What was built: `GET /api/metrics` ([The API](#the-api)), the dashboard's
**Now** (agents and slots, the queue, tickets in review, blocked tickets with their reasons, from
`ls`) and **Over time** (throughput; cycle time per ticket split into agent time, waiting for the
human and the rest; tokens and turns per day and per ticket against their budgets; blocked reasons
by `kind`; failed `ready-for-review`, `check` and `nudge` apart; mime's refusals; barre's refusals
for what barre still keeps, saying so), with Recharts, and the questions waiting still on top.

What was checked, with the day of real tickets of 2026-11-29 (15 tickets, 28 turns): `/api/metrics`
agreed with `regisseur ls` on every ticket's turns and tokens, and with regisseur's event record on
agent time (2,709 s, the sum of `turn.ended` seconds), on each done ticket's cycle time (from its
state changes; w3-dashboard's starts at its `ticket.seen`, the first ticket to have one), on
throughput (14 done) and on failed ready-for-review (2 checks, 20 accepted). It agreed with mime's
record on refusals (1 on 2026-11-28, 9 on 2026-11-29). The check found one miscount, fixed in #86:
`accepted` counted every ready-for-review message, including the ones regisseur refused; it now
counts a ticket's move from `in-flight` to `review`. The page was looked at, rendered, at 1440×900
and at 400 wide, and its layout fixed in #87 (the choices of #87 are in [The views](#the-views)).

How each number is made, as built (the page lists the gaps it has under "What these numbers can't
say"):

- **Throughput**: tickets by the day of their last `ticket.state` to `done`.
- **Cycle time**: from `ticket.seen` (else, for a ticket from before #84, the first `in-flight`,
  and the page says the queue isn't counted) to the last `done`. *Agent time* is the sum of
  `turn.ended.seconds` for the ticket. *Waiting for the human* is each question to the human, from
  mime's record, to its answer (by `refs`; with none, the first answer to that agent after it; one
  never answered counts to the ticket's end, or to now while it goes on), joined to the ticket by
  the VM id in `ROLE:VM`, plus the time in `review` until the next state. The rest is queue,
  blocked and idle time.
- **Tokens and turns**: `turn.ended` by day and by ticket. A ticket's budget is the sum of its
  agents' budgets from `agent.spawned`; no budget in the record (before #84) is shown unknown, not
  zero. A day's limit is the sum of the limits of the agents that had a turn that day. A turn with
  a total but no split (before #84) counts in the total only; a turn with no tokens (failed) is
  counted as such.
- **Blocked reasons**: `ticket.state` to `blocked`, by its `kind`; before #84, `unknown`.
- **Failed ready-for-review**: `not-ready` by `kind`; before #84 they have none and only the check
  wrote them, so they are counted as checks, and nudges before then are not known.
- **Refusals**: mime's `outcome: "refused"` lines by day and `reason`. barre's: its viewer's
  `recent`, asked at most every 30 seconds, from the earliest line it still keeps.

Choices made, for review: the aggregates are built from **30 days**, not 7, so the range can be
widened without a new read (the ticket's text says 7: it is the default and the page's first
range); a range is whole UTC days, so "today" is the day so far; the numbers are **in memory** and
rebuilt on a restart, with pages of 1000 lines; a tool that's down at start leaves its numbers
`available: false` and the app keeps retrying, and one that goes down later keeps its old numbers
marked stale; the aggregates drop what is 35 days old. Recharts 3.11.3 (MIT) brings d3's modules
(ISC, BSD-3-Clause) and a Redux toolkit, all listed in `web/LICENSES.md`; the bundle is about
235 kB gzipped larger.

W2 is done: the human checked each part of its done-when on the host. The agent of ticket
guide-web-app asked where its guide goes; the question was first on the dashboard; the human
answered it in the ticket view and the agent went on to its pull request (#79). The answer is in
mime's record from `human` with `via: "viewer"`, and the question in its refs. The human stopped
ticket w3-numbers from the app: committed `cancelled` by regisseur's App with "stopped by the
human, from the web app", its VM removed. A `POST` without the token, with a wrong one, or from
another `Origin` was refused, and so was an answer to a message that isn't a question.

What was built: the server has `GET /api/session`, `POST /api/answer` and
`POST /api/stop` ([The API](#the-api)), and the front end has the answer box under an open
question (the answer shows at once as the human's, and the record's line replaces it), the stop
button with a confirmation in the page, and the dashboard's first part, the questions waiting
for the human with how long each has waited, each opening its ticket. A stop says where it came
from, as the answer does: regisseur's control.rs adds `via: "viewer"` to a request that came on
the viewer socket (and removes any `via` a client sent), so a stop from the app commits "stopped
by the human, from the web app" and its `ticket.state` event carries `"via": "viewer"`; one on the
control socket (`regisseur stop`) commits "stopped by the human, with regisseur stop", with no
`via`. Choices made,
for review: a token is 256 random bits held in the process's memory, with its birth time, and
valid for 12 hours; a table of the tokens made (at most 1000, the oldest dropped) is the
secret, so a restart forgets them all and no hash or signature library is needed. The
front end fetches one on its first write, keeps it in memory, and asks for another once if the
server says it isn't valid. A question is *open* as in the page: an accepted `question` from one
of the ticket's agents now listed by regisseur to `human`, with no accepted `answer` from
`human` to that agent that names it in its `refs` (an answer with no refs, from a shell, closes
the agent's earlier questions). The stop's confirmation says the ticket becomes cancelled, the VM
goes, and a turn in progress is lost (open question 8: a `review` ticket isn't made harder to
stop). The request body is read only for a `POST`, up to the limit.

W1 is done: the human checked each part of its done-when on the host. `webapp` at the host's tailnet
address on port 8080, from the laptop, showed the tickets (the finished ones too), a ticket's
conversation and the live stream, and a reload showed the last hour. A request with a wrong `Host`
or `Origin` was refused with 403. From a µVM, the connection was refused by barre ("no rule for
this address and port"). The role refused `webapp_client_ranges` that reach 10.200.0.0/16. The
libraries and their licenses are in `web/LICENSES.md`, checked by the build.

What was built: `crates/webapp` has the read routes of [The API](#the-api), the checks of [What a
browser can do](#what-a-browser-can-do) that apply to reads (Host, Origin, no CORS, the headers), the
front end embedded from `web/dist` when it's there (without it, `/` says it isn't built), and the
Ansible role and `scripts/install-webapp`. Its tests (`cargo test -p webapp`) cover the Host and
Origin checks, the headers, routes against fake sockets, a missing socket, and resuming the streams.
The front end (`web/`) is the tickets, a ticket's conversation and the live stream, read only.

What W1 settled, where the design says otherwise or nothing: the port is 8080 (`webapp_port`; the
design's `listen` example says so too). Choices made on the way: `/api/stream` without a `Last-Event-ID` starts all three tools (regisseur, mime and, since barre keeps a record, barre) from the last hour (a ULID for an hour ago as `after`), so a reload shows the recent past, and the front end keeps the newest 300 events; with one, from the cursor; a ticket's
messages are found by its agents' `ROLE:VM` endpoints (as mime names them) by the agents a task from system for the ticket names in the record (so a finished ticket, whose VMs regisseur no longer lists, still shows its conversation), and by `refs` naming the ticket (open question 6); and `IPAddressAllow` names the tailnet's
range beside the listening address, because systemd filters on the other end of a packet and the
human's browser is on it.

Choices of the front end, for review. The libraries are listed with their versions and licenses in
`web/LICENSES.md`, and the build fails on one that isn't MIT or as permissive. Checking them
changed two versions from the newest: **Tailwind 3**, not 4, and **Vite 7**, not 8, because Tailwind
4 and Vite 8 both depend on `lightningcss`, which is MPL-2.0; and **no Babel** (esbuild compiles the
JSX, so no `@vitejs/plugin-react`), which dropped `caniuse-lite` (CC-BY-4.0) and a large tree. TypeScript
7 is Apache-2.0. Radix is two primitives so far (scroll area and tabs); the shadcn habit of `clsx`,
`tailwind-merge` and `class-variance-authority` is not followed, a ten-line helper does it. Routing
is the History API and a dozen lines, not a router. The stream is `fetch`, not `EventSource`, so a
reconnect after any failure, an error status included, sends `Last-Event-ID`. Tests use Node's own
runner: no test library was added. Not in W1: Markdown (agent text is shown as text), the egress
view, the graph, Motion and Recharts.

## Later

- **An identity layer**, when more than one person reaches it, or when approvals come (principle 8,
  [open question 12](../architecture.md#open-questions)): Tailscale's identity, or a passkey. Then
  the record says whose answer it was.
- **TLS** where the network isn't already encrypted.
- **Notifications** when a question is waiting.
- **The three.js view.**

## Open questions

1. **Durable egress history.** The dashboard's refusals over weeks need more than barre's in-memory
   window and the journal's retention. barre keeping its own record, as mime does, is the clean
   answer; it makes barre's change larger than a viewer.
2. **Resuming streams.** mime's record has ids; regisseur's events will have; barre's lines have
   none yet. SSE's `Last-Event-ID` needs one per source, or a gap is possible after a restart.
3. **Who checks the answer's reference.** The web app looks up the open question; mime could
   enforce that an `answer` refs a question of the agent it goes to, for every sender, shell
   included. That belongs to mime's schemas, and to the instance.
4. **Retention** of the event record and of mime's: how long, and whether the dashboard's
   aggregates are kept after raw lines go.
5. **Schema versions** of the event record and the record's messages, so old lines still draw
   (the same as [mime open question 7](mime.md#open-questions)).
6. **The ticket's messages.** mime's record links messages to an agent by VM id and by `refs`;
   whether that is enough to build a ticket's conversation after its VM is gone, or regisseur's
   event record should name each message's ticket.
7. **The libraries.** Current versions and licenses, verified at W1 (see above). The set is the
   human's; the point is to have checked it.
8. **What the stop button costs.** A stop of an agent in the middle of a turn loses that turn.
   Whether the confirmation says so, and whether stopping a `review` ticket should be harder.
9. **The graph's drawing.** Decided at W4: a canvas layer, drawn by our own code. React Flow with
   custom nodes and edges dropped frames on the generated day's busiest hour at 4× slowed CPU from
   32 agents; the canvas held 60 fps to 67 ([W4](#milestones) has the numbers). The graph's text that
   must be reachable (a question waiting, a refusal) stays in the DOM beside the canvas.
10. **Visual assets.** Which fonts and textures, and that each is open-licensed and embeddable;
    checked with the libraries at W1.

## Schedules in the app (S2, S3)

S3 moved schedules to the work repo and out of the Instance tab (which has no Schedules cards now).
The **Recurring** section of the Tickets board has a row per schedule: its name and title, when in
words (`cronWords`), the next run and a `paused` chip; **New schedule** sits beside **New ticket**.
A schedule's page, `/i/<name>/tickets/schedules/<schedule>`, is a document like a draft's: title,
a line of facts (when, zone, state the runs are made in, followed by, next run or paused), **Edit**,
**Pause** or **Resume** and **Delete** (after the usual in-page confirmation), the template as
Markdown, and **its runs**, newest first, each with its state and, once finished, its reason,
linking to its conversation. **Edit** and **New schedule** use the ticket form with cron (and its
words, as typed), zone, state and followed-by added, and Save in place of Queue. "made by schedule
<name>" links to the schedule's page. The API is above (`/api/schedules`); see
`docs/design/schedules.md`.

### Made by, and nothing to do (S2)

A ticket a schedule made (`origin: schedule:<name>`) says "made by schedule <name>" where a proposed
ticket says "proposed by": on the board (drafts and running rows), on the ticket page, and under the
conversation's title. The name links to its card on the Instance tab. Its timeline words
`schedule.ran` ("made by schedule <name> for <time>") and `nothing-to-do` ("nothing to do: <text>"); the
conversation shows the worker's `nothing-to-do` as a message with its text as the headline, and the
finished ticket's reason shows on the board's Finished list. See `docs/design/schedules.md`.
