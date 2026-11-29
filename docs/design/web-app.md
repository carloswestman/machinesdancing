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
| Build | Node only on the build machine. `npm ci --ignore-scripts` from a lock file, Vite builds static assets, and they are embedded in the Rust binary. hemlock gets one static binary, installed by Ansible like the others, and never runs Node or npm. | Same install story as every tool; npm's supply chain stays off the host that holds credentials. |
| Origin | The binary serves the app and a JSON and SSE API on **one origin**. No third-party CDN, font or script: everything is in the binary. | Nothing to fetch from outside, nothing to allow; a strict CSP is possible. |
| Where it listens | On **one configured address**, in the host's configuration (the file Ansible writes), not the instance: on hemlock, its tailnet address. Never on localhost, the LAN or the µVM network, and it refuses to start if the address is one of those. The human's choice. | Reachability is the boundary. It works on any private network, and it doesn't depend on Tailscale. |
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
| Viewer socket | `/run/regisseur/viewer.sock`, group `webapp`. Operations: `ls`, `show`, `follow`, `stop` from [Watching it](regisseur.md#watching-it), and the new `events` below. Nothing that sets a state but `stop`, which is the human's `cancelled`. |
| `ls` gains | The slots (`max_agents`, in use), the queue's length and order, each ticket's budget limits next to its spend, and the VM id of each agent (so the web app can join it with mime's and barre's records). |
| Event record | `/var/lib/regisseur/events/<date>.jsonl`, append-only, one line per event: a state change (ticket, from, to, reason, by whom), a spawn or a removal (agent, VM id, role), a turn started or ended (agent, turn number, duration, tokens in, out and cache, outcome), a check of a `ready-for-review` (passed or why not), a budget reached, a conflict or review delivered. A line has an id, a time and a schema version. Today `follow` streams events from memory, so the record is new, and `follow` is rebuilt on it: it reads from the record and then streams what is appended. |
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
| Viewer socket | `/run/mime/viewer.sock`, group `webapp`. Operations: `log` (the record, from an id or time, filtered by endpoint, ticket ref or type), `follow` (the record as it grows, one JSON line each, accepted or rejected), `ls` (the attached endpoints), and `send`, **only** of type `answer`, **only** from `human`. |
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
| Viewer socket | `/run/barre/viewer/viewer.sock`, group `webapp`, read only: `follow` (decisions as they happen, from the last N or from an id) and `recent` (the last N, filtered by VM id). No writes, and nothing about policy or credentials. |
| What flows | The log lines barre already writes to the journal: one JSON line per DNS query and per connection, with VM id, name, port, decision and reason, bytes and duration ([barre.md](barre.md)). Credentials never appear in them: barre logs a header's *name*, never its value. |

*Cost.* A ring buffer of recent lines in memory (a few thousand), a broadcast to the listeners,
a listener. barre has no new dependency and its policy path is untouched. The journal remains
barre's durable log: the ring buffer is for the view, so a restart of barre loses the app's
backlog, not the record. If the dashboard needs refusals over weeks, barre keeps its own durable
log, not the journal ([open questions](#open-questions)).

### jete: nothing

The web app never talks to jete. Which VMs exist, with their ids and addresses, comes from
regisseur's `ls`, which already asks jete. If the human wants a VM's detail, they use `jete ls`
on the host. The one thing jete provides is its firewall, which keeps the µVMs away from the web
app ([Reach](#who-can-reach-it)).

## How it fits

```mermaid
flowchart LR
    human([Human: browser on the tailnet])
    subgraph host[hemlock]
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

| Route | Gives |
|---|---|
| `GET /api/tickets`, `/api/tickets/:id` | regisseur's `ls` and `show`. `/api/tickets?finished=N` (0 to 200, 20 by default) also lists the N most recently finished tickets, newest first, after the others; the tickets view shows them below, quieter, each opening its ticket view |
| `GET /api/tickets/:id/messages` | The ticket's conversation: mime's record, for the ticket's agents and `system`/`human` messages with its refs |
| `GET /api/stream` | SSE: regisseur's events and mime's records, merged, each with its source and id |
| `GET /api/egress?vm=ID`, `/api/egress/stream` | barre's `recent` and `follow`, per VM |
| `GET /api/metrics?range=…` | The dashboard's numbers ([below](#the-views)), computed from the event record and mime's record |
| `GET /api/session` | A fresh CSRF token (`{"token", "expires_in"}`; [Security](#security)) |
| `POST /api/answer` | `{ticket, question, text}`: an `answer` to the agent that asked, as `human`, with the question's id in `refs`. Answers `{id}`, the message's. `403` without a valid token in `X-CSRF-Token` or without the app's own Origin; `409` if the question isn't an open question of the ticket; `422` with mime's own words if mime refuses it |
| `POST /api/stop` | `{ticket}`: regisseur's `stop`. Answers `{ticket, state: "cancelled"}`; `404` for a ticket regisseur doesn't know, `409` with regisseur's words if it refuses |

A write's body is JSON (`Content-Type: application/json`), at most 16 KiB (`413` past it), with no
field but the ones named (`400`).

The web app caches nothing beyond a short window; the tools are the truth. History is read from
the tools' records on start, so a restart of the app loses nothing.

## The views

1. **Dashboard.** Now: agents and slots, the queue, tickets in review, blocked tickets and their
   reasons, questions waiting for the human (the first thing on the page, with how long each has
   waited). Over time: throughput (tickets done per day), cycle time split into *agent time* (the
   turns) and *waiting for the human* (a question's time to its answer, review time), tokens and
   turns per ticket and per day against their budgets, blocked reasons, failed
   `ready-for-review`, and mime's refusals. Charts for the time series.
2. **Ticket view.** A chat: the `task`, the agent's progress and questions, the human's answers
   inline with a box to answer an open question, reviews, conflicts and the checks (`not-ready`
   with its reason), each with its refs; the ticket's state changes and turns as a timeline beside
   it, the pull request linked out. A stop button, with a confirmation.
3. **Live graph**, the home page ([Look and feel](#look-and-feel)). React Flow: the human, `system` and the agents as nodes, messages as edges
   that pulse as they arrive and carry their counts; a refused message shown as such. Clicking an
   edge shows its messages; clicking a node, its ticket.
4. **Egress.** Per VM, barre's decisions as they happen: allowed and refused, with names, ports
   and reasons, and bytes.
5. **Later:** a three.js view of the same graph, as a showcase (see [Look and feel](#look-and-feel)
   for when WebGL may take over the graph's drawing). Not part of the milestones; it changes
   nothing in the API.

Where the numbers come from:

| Number | From |
|---|---|
| Agents, slots, queue, states, blocked reasons | regisseur `ls` |
| Turns, tokens, durations, throughput, cycle time | the event record |
| Time waiting for the human | mime's record: a `question` to its `answer`, joined on the agent and ref |
| Failed `ready-for-review`, `not-ready` | the event record (the check) and mime's record |
| Refusals | mime's record (messages rejected, with reasons) and barre's log (connections refused) |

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
  driven by the same events as the feed, so the two can't disagree.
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

## Security

The web app is the one tool that takes requests from a browser, and its user is the human: anyone
who reaches it acts as the human, so access to it is as sensitive as the human's GitHub account.
Against that:

### Who can reach it

- It listens on **one configured address** (`listen = "100.x.y.z:8080"`, in the host's configuration file that Ansible writes, not in the instance), the
  tailnet's on hemlock. Not on `0.0.0.0`, not on localhost, not on the LAN. At start it refuses
  an address that is loopback, unspecified, in jete's µVM range (`10.200.0.0/16`) or not
  assigned to the host. It works the same on any private network; Tailscale is how hemlock
  happens to provide one, and the app reads no Tailscale header.
- **No µVM can reach it.** Every µVM's traffic is handed to barre's port on its own `.1` by jete's
  firewall (an `nftables` redirect), where barre decides by *name*; the host's input chain lets
  in only that port, and nothing is forwarded to the host's other addresses
  ([jete.md](jete.md), M2). A µVM that connects to the tailnet address is redirected to barre,
  which has no rule for it and refuses it. A µVM given `--host-port` or `--allow` rules by hand
  reaches only what they name, and none names the web app. A test on hemlock checks it from a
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
on hemlock by Ansible (`scripts/install-webapp`), and `webapp serve` as a systemd service under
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
- Its configuration is the listening address, the allowed host names and the three socket paths,
  in a file Ansible writes. It reads no instance.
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
| W1 (done) | Read-only, live | `webapp` on hemlock, reached from the human's laptop over the tailnet, shows the tickets, a ticket's conversation and the live stream while a real ticket runs. A request with a wrong `Host` or `Origin` is refused. Run from a µVM, a connection to its address fails, with barre's refusal in the log. The libraries are checked: versions and licenses listed in the repo. |
| W2 (done) | Answer and stop | On a real ticket the agent asks a question; the human sees it first on the dashboard, answers it in the ticket view, and the agent continues. The human stops another ticket from the app. A `POST` without the CSRF token, or from another origin, is refused. Both are in the records: the answer from `human` with `via: "viewer"`, the stop as a commit by regisseur's App saying "stopped by the human". |
| W3 | The dashboard | The dashboard shows the KPIs and time charts of [The views](#the-views), computed from the records, including the split of cycle time into the agent's and the human's, and they agree with `regisseur ls` and mime's log on a day of real tickets. |
| W4 | The graph and the timeline | The live graph is the home page and shows a real ticket's messages travelling as they happen, a refusal included, stopping where it was refused; a question waiting, a blocked ticket and a refusal are each unmistakable at a glance, in that order of weight; each ticket has its timeline. It holds its frame budget on a laptop with a day's traffic replayed, reads with `prefers-reduced-motion` on, and the style guide is in the repo. |

W2 is done: the human checked each part of its done-when on hemlock. The agent of ticket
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

W1 is done: the human checked each part of its done-when on hemlock. `webapp` at the host's tailnet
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
design's `listen` example says so too). Choices made on the way: `/api/stream` without a `Last-Event-ID` starts both tools from the last hour (a ULID for an hour ago as `after`), so a reload shows the recent past, and the front end keeps the newest 300 events; with one, from the cursor; a ticket's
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
9. **The graph's drawing.** React Flow with custom nodes and edges, or a canvas or WebGL layer from
   the start. Decide at W4 with a replayed day's traffic: the first that holds the frame budget
   wins, and the data it is given is the same.
10. **Visual assets.** Which fonts and textures, and that each is open-licensed and embeddable;
    checked with the libraries at W1.
