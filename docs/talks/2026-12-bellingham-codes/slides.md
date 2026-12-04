---
theme: neversink
colorSchema: light
title: 'machinesdancing: a governed team of AI agents'
info: |
  machinesdancing: running a team of AI agents as a governed system.
  Bellingham Codes Show and Tell, 3 December 2026. 15 minutes, with a demo.
layout: cover
class: cover-photo
transition: slide-left
mdc: true
---

# machinesdancing

<div class="text-3xl pt-2">Don't prompt compliance. Enforce it.</div>
<div class="text-xl opacity-80 pt-1">Running a team of AI agents as a governed system</div>

<div class="pt-10 text-lg">

**Carlos Westman** · CTO at relativo.io

</div>

:: note ::

Bellingham Codes Show and Tell · 3 December 2026

<!--
Under 30 seconds. Carlos, CTO at relativo.io, new in Bellingham.

"I let AI agents write code on my projects, every day. This talk is about doing that without
handing them my identity, my keys and my laptop: each agent in its own small VM, with the rules
held by the system around it, not by a prompt. Ten minutes of why and how, then I'll show it
running."

Time plan (15 min): why 2.5 min (slides 2, 3), how 4.5 min (4 to 7: the cast, the stack, what we
may say, the policy file), where it stands and demo 6 min (8, 9), what's next and questions 2 min
(10, 11). The whole picture and a ticket's life are in the backup. The whole picture and a ticket's life are in the backup.
-->

---

# How agents run today

<div class="grid grid-cols-2 gap-10 pt-4 items-center">
<div>

<div class="bx bx-host">
<div class="bx-label">Your laptop: one user, one kernel</div>
<div class="bx bx-risk mx-auto text-center" style="width:70%">Claude Code / OpenCode</div>
<div class="bx-prompt mt-2">CLAUDE.md / AGENTS.md: never push to main · update the ticket · don't touch prod · ask first</div>
<div class="pt-2 text-center">
<span class="chip bx-risk">~/.ssh</span>
<span class="chip bx-risk">git credentials</span>
<span class="chip bx-risk">API keys</span>
<span class="chip bx-risk">all your files</span>
<span class="chip bx-risk">the LAN</span>
<span class="chip bx-risk">production</span>
<span class="chip bx-risk">any site</span>
</div>
</div>

</div>
<div>

- They run **as me**: everything I can reach, they can reach.
- The rules are **a prompt**, and the permission prompts I click through.
- A prompt can be **misread, forgotten, or talked out of** by a web page or an issue.
- Every permission prompt is a human **watching panes**.

</div>
</div>

<div class="mt-6 p-4 rounded border-l-4 border-red-500 bg-red-50">

**We prompt for compliance.** The prompt holds the rules; the agent holds our identity and our data.

</div>

<!--
About a minute. This is how most of us run agents, me included: Claude Code in tmux panes, as my
own user. Everything I can reach, it can reach: SSH keys, git credentials, API keys, every file,
the LAN, production.

The safeguards are text: a CLAUDE.md that says "never push to main". An agent can misread that, or
forget it in a long session, or be talked out of it by something it read: a README, an issue, a web
page (prompt injection). And the permission prompts mean someone has to sit there clicking.

To let agents do more with fewer prompts, the limits have to be held from outside the agent.
-->

---

# Don't prompt compliance. Enforce it.

<div class="h-80 flex items-center">
<div class="w-full p-8 rounded border-l-8 border-emerald-600 bg-emerald-50 text-3xl leading-snug">

**The prompt holds the task; the system holds the rules.**

</div>
</div>

<!--
The core of the talk; about 45 seconds. One line, and let it sit. The next slides show how: the
tools, the stack, the drawing of who may say what, and the one file that holds it all.

If there's time for examples, every rule we used to write in CLAUDE.md is now held by something:
- "Never push to main, never merge": a GitHub ruleset; I'm the only code owner.
- "Don't leak the API key": there's no key inside. barre sets the Claude and GitHub tokens on the way
  out. We searched the µVM's memory-backed files and environment for both: nothing (barre G2).
- "Only use the sites you need": barre. Anything else doesn't even resolve (NXDOMAIN).
- "Ask me before deciding X": mime. Declared channels, typed messages, the rest refused with a
  reason. On the real ticket w4-steady, mime refused a message, the agent read the reason and sent a
  correct one; the web app drew the refusal stopping on its edge.
- The lead: on 3 December a lead (ticket ground-control) proposed two tickets as drafts. It can't
  queue them; I clicked Queue, and workers shipped them as #113 and #114 that evening.
- "Update the ticket, rebase on main": regisseur's rules. A ready-for-review naming a PR that doesn't
  exist got not-ready. When main moved and conflicted (#59), regisseur undid its merge, sent the
  agent a conflict naming the file, and the agent resolved it (R2, 29 November).
- "Stop if you're stuck": a budget per role; spent, the ticket is blocked, not looping.

The green line is PRINCIPLES.md, principle 1: a rule an agent can break by misreading it is only a
suggestion. Honest limit: a gate checks form, not meaning. It limits the blast radius; my review is
for whether the idea is good.

Sources: docs/design/barre.md (G1, G2), docs/build-order.md (W4), docs/design/regisseur.md (R1, R2),
the work repo's history (ground-control, 3 December).
-->

---

# The cast

<div class="opacity-80 pb-5">Small tools, each with one job, named from ballet. <b>Rust, on Firecracker/KVM, nftables, vsock and rustls.</b> Each usable on its own.</div>

<div class="cast">

<ToolIcon name="jete" />
<div><div class="cast-name">jete</div><div class="cast-meaning">jeté: a leap</div></div>
<div class="cast-role">µVM lifecycle</div>
<div>Boots jailed Firecracker <b>µVMs</b>; runs commands over <b>vsock</b></div>
<div class="cast-status cast-built">built</div>

<ToolIcon name="barre" />
<div><div class="cast-name">barre</div><div class="cast-meaning">the rail dancers hold</div></div>
<div class="cast-role">Egress and secrets</div>
<div><b>Network permissions</b> by name; <b>TLS</b>: checks the server name, terminates it only to do <b>credential injection</b>; logs it all</div>
<div class="cast-status cast-built">built</div>

<ToolIcon name="mime" />
<div><div class="cast-name">mime</div><div class="cast-meaning">the gestures dancers talk with</div></div>
<div class="cast-role">Message bus</div>
<div>Typed <b>messages</b> over declared <b>channels</b>, checked against a <b>schema</b>; refuses with a reason; records everything</div>
<div class="cast-status cast-built">built</div>

<ToolIcon name="regisseur" />
<div><div class="cast-name">regisseur</div><div class="cast-meaning">runs the show, calls the cues</div></div>
<div class="cast-role">Control plane</div>
<div><b>Tickets</b> in git, roles, <b>workflow rules</b>, <b>budgets</b>; spawns and destroys agents</div>
<div class="cast-status cast-built">built</div>

<ToolIcon name="webapp" />
<div><div class="cast-name">loge</div><div class="cast-meaning">the box seat at the theatre</div></div>
<div class="cast-role">The web app: the human's view</div>
<div><b>Live graph</b> and replay; answers and notes <b>as the human</b></div>
<div class="cast-status cast-built">built</div>

</div>

<!--
About 45 seconds. Say each name once. A month ago at the Linux users group, only jete and barre
existed; mime, regisseur and loge (the web app; a loge is the box seat you watch the show from) have been built since.

Tools, not a monolith: jete knows nothing about agents; barre never reads jete's state; mime knows
nothing about VMs. Only regisseur knows what a "ticket" or an "agent" is. Lower tools never depend on
higher ones.

barre and TLS: on every HTTPS connection it checks the server name in the handshake (SNI) against the
allowlist, and otherwise passes bytes it can't read. Only for the hosts where it adds a credential
(the model API, GitHub) does it terminate TLS, with its own CA that the guest image trusts, so it can
set the token on the request. That's how the µVM holds no secret.

The agent program inside the µVM is Claude Code today, plugged in through a harness adapter (a
TOML file); OpenCode is next.
-->

---

# The stack

<Stack />

<div class="text-xs opacity-70 pt-2">Read a column down: each tool, and what it stands on. Green: ours. White: other people's.</div>

<!--
About 30 seconds; don't read it. The point: it's plain Linux all the way down, and small. Each
tool is ours; everything under it is Linux and other people's software.

- jete: Firecracker and its jailer on KVM; a tap per µVM and one nftables table; XFS reflinks for
  disks; pidfd and flock. vsock to jete-agent in the guest.
- barre: no capabilities, seccomp, its own user. jete's nftables redirect every TCP connection and
  DNS query to it; it reads the original destination, answers DNS itself, checks SNI. It
  terminates TLS (rustls, with its own CA the guest trusts) only for hosts where it adds a
  credential.
- mime: no IP network at all. The agent's side is a CLI over vsock port 1025; the socket a
  connection arrives on is the sender's identity. JSON Schema per message type; an append-only
  record.
- regisseur on top: the only one that knows what a ticket or an agent is. Its state is git.
- The web app: a hyper server and a React front end, listening only on the tailnet address, talking
  to the tools through narrow viewer sockets. It holds no root.

Rust, static musl binaries, about 23k lines; the web app about 11k lines of TypeScript.

Sources: crates/*/Cargo.toml, docs/design/{jete,mime,web-app}.md, web/package.json.
-->

---

# What we may say <span class="text-2xl opacity-60">(current configuration)</span>

<div class="grid grid-cols-[520px_1fr] gap-6 items-center">

<div class="mg-circle mg-circle-gh" style="width:520px;height:478px">
<svg class="mg-ring" viewBox="0 0 520 478" width="520" height="478">
<defs><marker id="mg-head" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0 L10 5 L0 10 z" fill="#059669"/></marker><marker id="ld-head" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0 L10 5 L0 10 z" fill="#d97706"/></marker><marker id="gh-head" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse"><path d="M0 0 L10 5 L0 10 z" fill="#475569"/></marker></defs>
<circle cx="260" cy="210" r="195" class="tl-outer"/>
<circle cx="260" cy="210" r="95" class="tl-sandbox"/>
<path d="M214 155 Q150 105 96 187" class="mg-arc" marker-end="url(#mg-head)"/>
<path d="M116 203 Q165 191 212 175" class="mg-arc" marker-end="url(#mg-head)"/>
<path d="M306 155 Q370 105 424 187" class="mg-arc" marker-end="url(#mg-head)"/>
<path d="M404 203 Q355 191 308 175" class="mg-arc" marker-end="url(#mg-head)"/>
<path d="M216 265 Q150 315 96 233" class="ld-arc" marker-end="url(#ld-head)"/>
<path d="M116 217 Q165 231 214 249" class="ld-arc" marker-end="url(#ld-head)"/>
<path d="M304 265 Q370 315 424 233" class="ld-arc" marker-end="url(#ld-head)"/>
<path d="M404 217 Q355 231 306 249" class="ld-arc" marker-end="url(#ld-head)"/>
<path d="M260 185 L260 239" class="mg-arc-no"/>
<path d="M224 186 Q150 300 196 414" class="gh-line" marker-end="url(#gh-head)"/>
<path d="M248 274 Q232 350 212 414" class="gh-line" marker-end="url(#gh-head)"/>
<path d="M274 274 Q292 350 306 414" class="gh-line" marker-end="url(#gh-head)"/>
<path d="M80 236 Q80 420 144 440" class="gh-line" marker-end="url(#gh-head)"/>
<path d="M440 236 Q440 420 376 440" class="gh-line" marker-start="url(#gh-head)" marker-end="url(#gh-head)"/>
</svg>
<div class="mg-at mg-node mg-worker tl-in" style="left:260px;top:167px">Worker</div>
<div class="mg-at mg-node ld-node tl-in" style="left:260px;top:257px">Lead</div>
<div class="mg-at tl-label tl-label-b" style="left:260px;top:130px">the sandbox</div>
<div class="mg-at mg-node" style="left:65px;top:210px">Human<div class="mg-sub">in loge</div></div>
<div class="mg-at mg-node" style="left:455px;top:210px">System<div class="mg-sub">regisseur</div></div>

<div class="mg-at mg-hub tl-mime" style="left:165px;top:210px">mime</div>
<div class="mg-at mg-hub tl-mime" style="left:355px;top:210px">mime</div>
<div class="mg-at mg-no" style="left:260px;top:212px">✕ lead ↔ worker</div>
<div class="mg-at gh-box" style="left:260px;top:442px"><div class="gh-title">GitHub <span>through barre, not mime</span></div><div class="gh-repos"><div class="gh-repo"><b>product repo</b><br>code, PRs</div><div class="gh-repo"><b>work repo</b><br>tickets</div></div></div>
<div class="mg-at gh-label" style="left:216px;top:372px;transform:translate(-100%,-50%);text-align:right">opens<br>the PR</div>
<div class="mg-at gh-label" style="left:260px;top:330px">reads</div>
<div class="mg-at gh-label" style="left:90px;top:340px;transform:translate(0,-50%)">I review,<br>I merge</div>
<div class="mg-at gh-label" style="left:426px;top:340px;transform:translate(-100%,-50%);text-align:right">polls PRs,<br>commits tickets</div>
</div>

<div class="ch-list">

<div class="ch-pair">
<div class="ch-head">System ⇄ Worker <span class="ch-why">the job, and its checks</span></div>
<div class="ch-dir"><span class="ch-arrow">system → worker</span><span class="mg-chip">task</span><span class="mg-chip">not-ready</span><span class="mg-chip">review</span><span class="mg-chip">conflict</span><span class="mg-chip">proposed</span><span class="mg-chip">progress</span></div>
<div class="ch-dir"><span class="ch-arrow">worker → system</span><span class="mg-chip">ready-for-review</span><span class="mg-chip">progress</span><span class="mg-chip">propose-ticket</span></div>
</div>
<div class="ch-pair">
<div class="ch-head">Worker ⇄ Human <span class="ch-why">what only I can decide</span></div>
<div class="ch-dir"><span class="ch-arrow">worker → human</span><span class="mg-chip">question</span><span class="mg-chip">progress</span><span class="mg-chip">reply</span></div>
<div class="ch-dir"><span class="ch-arrow">human → worker</span><span class="mg-chip">answer</span><span class="mg-chip">note</span></div>
</div>
<div class="ch-pair ch-lead">
<div class="ch-head">Lead ⇄ Human <span class="ch-why">I say what I want; it asks</span></div>
<div class="ch-dir"><span class="ch-arrow">human → lead</span><span class="mg-chip ld-chip">note</span><span class="mg-chip ld-chip">answer</span></div>
<div class="ch-dir"><span class="ch-arrow">lead → human</span><span class="mg-chip ld-chip">question</span><span class="mg-chip ld-chip">reply</span><span class="mg-chip ld-chip">progress</span></div>
</div>
<div class="ch-pair ch-lead">
<div class="ch-head">Lead ⇄ System <span class="ch-why">it proposes; I queue</span></div>
<div class="ch-dir"><span class="ch-arrow">lead → system</span><span class="mg-chip ld-chip">propose-ticket</span></div>
<div class="ch-dir"><span class="ch-arrow">system → lead</span><span class="mg-chip ld-chip">task</span><span class="mg-chip ld-chip">proposed</span><span class="mg-chip ld-chip">progress</span></div>
</div>
<div class="ch-pair ch-none">
<div class="ch-head">No channel at all</div>
<div class="ch-dir"><span class="mg-no">✕ worker ↔ worker</span> <span class="mg-no">✕ lead ↔ worker</span> <span class="mg-no">✕ human ↔ system</span></div>
</div>

<div class="pt-2 text-xs opacity-70">Anything else: refused, with a reason, and recorded.</div>

</div>
</div>

<!--
About a minute. The whole conversation an agent can have, on one slide. This is every channel in the
instance; the next slide shows the file that says so; mime refuses anything else, with the reason, and records everything,
refusals included.

Two levels. Inside the dashed circle, the sandbox: the agents, worker and lead, each in its own
µVM. Outside, the two who hold authority and run on the host: me, in the web app, and the system,
regisseur. Every arrow crosses the sandbox's edge, and the only way across is mime: it checks the
channel, the type and the schema, and records the message. (The network's way out is barre; that's
not a conversation, so it isn't drawn here.)

The list on the right is every channel, most important first. One ticket, in order: the system
sends the task; the worker asks me a question and I answer; it keeps me posted (progress); I may
send a note and it replies; it says ready-for-review, which the system checks (not-ready if it
isn't); a review I leave on GitHub comes back as review; if main moves and conflicts, conflict.
review and conflict start outside the bus: GitHub isn't on it. regisseur polls GitHub every minute
(no webhooks: hemlock isn't reachable from outside), and the instance's rules turn
review.submitted into review (send-review) and main.updated into conflict (update-branches). A
merge moves the ticket to done and the µVM goes.
GitHub, at the bottom, is the other way out of the sandbox: through barre, not mime, and with
each role's own GitHub App. Two repos: the product repo (the code and its PRs) and the work repo
(the tickets, one Markdown file each). The worker pushes a branch and opens the PR on the product
repo; it has no token for the work repo at all. The lead reads both, never writes. regisseur commits
every ticket change to the work repo with its own App, and polls the product repo each minute: a
review I submit becomes review, main moving becomes conflict. I review and merge on GitHub.

Read it from the inside out: each agent has exactly two peers, both outside the sandbox: me and the
system. Agents never talk to each other: no worker to worker, no lead to worker. The worker asks
me (question), keeps me posted (progress), and answers my notes (reply); I answer or send a note. The system gives it the task, and its checks: not-ready, review,
conflict. The worker tells the system it's done (ready-for-review), which the system checks: branch
pushed, PR open, or not-ready.

What's missing matters as much:
- No worker to worker. Agents can't coordinate, or pass on what one was denied, without a channel
  the human declared (principle 7: authority doesn't travel with a message).
- The human doesn't talk to the system over the bus. I still act on it, through narrower paths that
  agents can't imitate: the web app writes, queues and stops tickets through regisseur's viewer
  socket (each change a commit in the work repo), and my reviews and merges on GitHub reach it by
  polling (review, conflict, done).
- Every message carries the sender's identity from the vsock connection, never from what the agent
  says.

propose-ticket and proposed, turned on since 1 December: a worker can propose a ticket it found outside its own (a
bug next door, a missing test). regisseur writes it as a draft, at most 3 open per worker, and
answers proposed: draft, or refused and why. Only I queue it.

The lead, inside the sandbox below the worker, in amber: an agent I talk with, which proposes tickets. It runs in its own
µVM like a worker (L3 part 2, #112, merged 3 December) and is as ephemeral: I start it, I close it.
On 3 December a lead proposed two tickets; I queued them, and workers shipped them as #113 and #114
the same evening. It is sandboxed like a worker, but works for me: nothing it does is new power, I can already write and queue
tickets in the web app and review on GitHub; it drafts, I decide. It adds no message types: with
me, question, reply, progress, and my answer and note; with the system, propose-ticket, and task,
proposed and progress back. notify-proposer, a rule, sends that progress (queued, in review, done,
blocked...) to whoever proposed the ticket, lead or worker: that's the new progress from system to
worker. No channel between the lead and the workers, on purpose: it reads more untrusted text than
any role, so it reaches a worker only through me, when I click Queue.

Sources: the instance's [mime] section; schemas in crates/regisseur/types/*.json and the instance's
mime/*.json (descriptions shortened).
-->

---

# machinesdancing policy is an instance configuration

<div class="grid grid-cols-[1.9fr_1fr] gap-4">
<div class="cfg-code">

```toml
# instance.toml: the team that works on machinesdancing. Names credentials, never holds them.
repos = [ { url = "https://github.com/carloswestman/machinesdancing", roles = ["worker", "lead"] } ]

[roles.worker]                                            # ACCESS: barre and GitHub
github_app = "machinesdancing-worker"
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api",
         "*.githubusercontent.com", "index.crates.io", "static.crates.io", "registry.npmjs.org"]
[roles.lead]                                              # the lead: I talk with it; it proposes
delivers = "messages"                                     # no branch, no PR; one at a time
github_app = "machinesdancing-lead"                       # reads only
# allow: the same seven names as the worker
budget = { turns = 60, tokens = 10_000_000, turn_minutes = 60 }

[regisseur]                                               # RULES: the system's bookkeeping
max_agents = 2
rules = [ { on = "review.submitted", do = "send-review" },
          { on = "main.updated",     do = "update-branches" },
          { on = "ticket.state",     do = "notify-proposer" } ]

[mime]                                                    # MESSAGES: who may say what, to whom
types = { question = "mime/question.json", answer = "mime/answer.json",
          progress = "mime/progress.json" }               # + regisseur's own, with their schemas
channels = [
  { from = "worker", to = "human",  types = ["question", "progress", "reply"] },
  { from = "human",  to = "worker", types = ["answer", "note"] },
  { from = "system", to = "worker", types = ["task", "not-ready", "review", "conflict", "proposed", "progress"] },
  { from = "worker", to = "system", types = ["ready-for-review", "progress", "propose-ticket"] },
  { from = "human",  to = "lead",   types = ["answer", "note"] },
  { from = "lead",   to = "human",  types = ["question", "reply", "progress"] },
  { from = "lead",   to = "system", types = ["propose-ticket"] },
  { from = "system", to = "lead",   types = ["task", "proposed", "progress"] } ]
```

</div>
<div class="text-sm space-y-3">

<div class="bx" style="padding:0.5rem 0.7rem"><b>Access.</b> Two roles, seven names each; <code>@claude</code> is a credential barre adds. Anything else: <code>NXDOMAIN</code>.</div>

<div class="bx" style="padding:0.5rem 0.7rem"><b>Rules.</b> A review reaches the agent; branches follow <code>main</code>; a proposer hears what became of its ticket.</div>

<div class="bx" style="padding:0.5rem 0.7rem"><b>Messages.</b> Eight channels, each type a JSON Schema: the drawing you just saw.</div>

<div class="p-3 rounded border-l-4 border-emerald-600 bg-emerald-50"><b>The whole boundary, in one file.</b> Widening it is a commit the human reviews, not a sentence the agent reads.</div>

</div>
</div>

<!--
About a minute. This is the real file: the instance that has been building machinesdancing since
23 November, about 3 KB. Reformatted for the slide (channels, rules, repos and the lead's budget as
TOML inline tables, comments shortened; the work repo and regisseur's App left out; the lead's
allow list, identical to the worker's, shown as a comment). Same meaning.

Read it as three boundaries:
- ACCESS: the worker's µVM reaches seven names: the model API, GitHub, and the crate and npm
  registries to build in the VM. Nothing else resolves. "@claude", "@github-git", "@github-api" name
  credentials barre sets on those requests; the values are on the host, never in the µVM, never in
  this file. The GitHub App is per role: no `workflows` permission, can't merge.
- MESSAGES: the full list. The worker can ask the human (question), report (progress), reply to a
  note; the human answers or sends a note. The system sends the task, and its checks: not-ready,
  review, conflict. The worker tells the system ready-for-review, and may propose a ticket it found
  outside its own (propose-ticket), which becomes a draft for me; proposed says what became of it.
  The lead: I talk with it (note, answer; it asks, replies, reports), it proposes tickets, and the
  system tells it what became of them (progress, from notify-proposer). That's all. There is no
  lead-to-worker and no
  worker-to-worker channel, so agents can't coordinate behind the human's back. task, not-ready,
  review, conflict, ready-for-review, note and reply are regisseur's own types: their schemas ship
  with regisseur (crates/regisseur/types/*.json), so the instance names them in channels only.
- The lead's role: delivers = "messages" (no branch, no pull request, one at a time), a read-only
  GitHub App, its own budget per ticket. Same egress as a worker.
- RULES: three, all turned on here. notify-proposer sends a proposer (lead or worker) a progress
  when its ticket is queued, in review, done, blocked, cancelled or discarded. regisseur refuses to load a rule whose message has no channel to
  the role (crates/regisseur/src/instance.rs).

Not in the file: the lifecycle itself. A ready-for-review is checked (branch pushed, PR open) or
answered not-ready; a turn that ends without a question or ready-for-review gets a nudge; a spent
budget (defaults: 30 turns, 5M tokens, 60 min a turn) ends blocked; only the human writes queued and
cancelled, and only the human merges.

Source: ~/github/machinesdancing-instance/instance.toml (private repo; commit e336cef),
docs/design/instances.md, docs/design/regisseur.md.
-->

---

# Where it stands: it builds itself

<div class="grid grid-cols-3 gap-6 pt-6 text-center">
<div class="p-4 rounded bg-emerald-50 border border-emerald-300">
<div class="text-5xl font-bold text-emerald-700">92</div>
<div class="text-sm pt-2">pull requests merged since 18 November</div>
</div>
<div class="p-4 rounded bg-emerald-50 border border-emerald-300">
<div class="text-5xl font-bold text-emerald-700">47</div>
<div class="text-sm pt-2">of them opened by worker agents, each from its own µVM</div>
</div>
<div class="p-4 rounded bg-emerald-50 border border-emerald-300">
<div class="text-5xl font-bold text-emerald-700">0</div>
<div class="text-sm pt-2">secrets inside a µVM</div>
</div>
</div>

<div class="text-sm compact pt-8">

| Done since November | Shown on real tickets |
|---|---|
| ✓ Secrets out of the µVM (barre G2) | A ticket to a PR; neither token found in the µVM |
| ✓ Ask the human over the bus (mime B1) | An agent asked, got the answer between turns, finished |
| ✓ Ticket to merge, unattended (regisseur R1, R2) | Queued → PR → review → merged → µVM gone |
| ✓ The human's view (web app W1–W4) | Live graph, replay, dashboard checked against the records |
| ✓ Tickets and notes from the web app (L1, L2) | Write and queue a ticket; a note to a running agent |
| ✓ A lead that proposes tickets (L3) | It proposed two; I queued them; workers shipped #113, #114 |

</div>

<!--
About 45 seconds. A month ago it was two tools and a hello world.

"machinesdancing is built with machinesdancing." Since 18 November, 92 PRs merged on the repo;
47 opened by the worker GitHub App from inside µVMs, every one merged by me. The newest: on 3
December a lead (ticket ground-control) proposed two tickets; I queued them, and workers shipped them
as #113 and #114 that evening. The first worker commit
was 23 November. (Source: gh pr list, merged since 2026-11-18, by author, on 3 December; the work repo's history.)

Safe to do because nothing the agent writes takes effect before I act: it can't merge, the host
changes only through Ansible that I run, no CI runs its code with secrets.

About 23,000 lines of Rust and 11,000 of TypeScript, started 31 October. Implementation with Claude
Code; architecture, principles and decisions are mine; tested on real Firecracker µVMs.

Then: "Let me show you."
-->

---
layout: section
---

# Demo

The web app, on hemlock, over the tailnet

<!--
Five minutes. Run sheet (rehearse twice, on the venue's network; tailnet up on the laptop):

1. Home: the live graph. Point at the agents, the messages travelling on edges, "Needs you" at the
   top (questions, blocked, refusals, strongest first).
2. Write a ticket (Tickets → new): a small, safe one prepared beforehand (a docs fix). Save as draft,
   then Queue. Say: that's a commit in the work repo, by regisseur's App.
3. Watch it spawn: a µVM appears on the graph, the `task` message goes to it.
4. Open the ticket: its Conversation and its timeline. Send a note with the Ask box; the agent
   replies at the end of its turn.
5. A refusal: show one in Needs you (a message mime refused, or a connection barre refused), and how
   it stops on its edge in the graph.
6. Time bar: replay a busy day (e.g. 2026-11-29, 15 tickets, 28 turns) at speed.
7. Dashboard tab: tickets, turns, tokens per day.

Fallbacks: if the new ticket is slow to start, switch to replay (step 6) and come back. If the
tailnet or venue Wi-Fi fails, use a screen recording made beforehand.

Never show: the token files, ~/.config/machinesdancing/, the instance repo's secrets.
-->

---

# What's next

<div class="grid grid-cols-2 gap-8 pt-4">
<div>

### Widening

- **Polishing the new agent role, Lead**: proposing tickets and reviewing PRs efficiently
- **More agent programs**: OpenCode, by a harness adapter file
- **Support for multiple instances**: one host, one trust boundary per owner
- **Skills** on a read-only disk, given by role
- **Faster spawns**: snapshots, a warm pool

</div>
<div>

### Open questions

- **More than one human**: who may approve what
- **Parking**: an agent waiting hours holds a µVM
- **Open source**: what it takes for others to run it

</div>
</div>

<div class="pt-8 text-lg text-center">

The human keeps the authority that can't be delegated: **queue, merge, deploy**.

</div>

<!--
About a minute. Next for the lead: the Lead tab in the web app, a chat (in review now), then L4:
it reviews a worker's pull request with evidence (tests, screenshots at two widths, a measurement)
and sends me a proposed review, which I post on GitHub or not. It still never reaches a worker
except through me.

Multiple instances: an instance is a trust boundary, not a project: one owner, one set of
credentials, one set of rules, one record. My own projects are one instance; work for an
organization or a client is another, with its own repos, GitHub identities and credentials, side by
side on one host (docs/design/instances.md, Several instances).

Open questions worth naming if there's time: more than one human (who may approve what), and parking
an agent that waits for hours (it holds a µVM and a slot).

Sources: docs/build-order.md (steps 9, 10), docs/design/lead.md.
-->

---

# Questions (for you too)

<div class="text-2xl pt-6 space-y-10">

- **How do you run agents today?** What would you need to hand them more?
- **Open source:** what would make you try this, or contribute?

</div>

<!--
Ask, then wait. Listen for: which agents they use, what they'd want them to reach, what stops them
(KVM on their hardware, setup, docs). Then their questions.

Likely questions, short answers:
- Why not containers? Shared kernel; for code nobody reviewed I wanted a hypervisor boundary.
- Do you decrypt TLS? Only for the hosts where barre adds a credential (the model API, GitHub),
  with its own CA the guest trusts. Everything else passes through, checked by name.
- Cost? Budgets per role: turns, tokens, minutes. The day of 15 tickets was 28 turns.
- Did AI write this? The code, mostly. Architecture, principles and decisions are mine, and every
  status claim points at a test or a milestone run on hemlock.
-->

---
layout: default
class: full-photo
---

<div class="photo-credit">Photo: Raimond Spekking, CC BY-SA 4.0, via Wikimedia Commons</div>

<!--
No words. Let the laugh happen, then Thank you.
-->

---
layout: center
class: text-center
---

# Thank you

<img src="/qr-repo.svg" class="mx-auto w-40 my-6" alt="QR code for github.com/carloswestman/machinesdancing">

[github.com/carloswestman/machinesdancing](https://github.com/carloswestman/machinesdancing)

---
layout: section
---

# Backup

---

# Backup: the whole picture

<div class="fit-width">

```mermaid
flowchart LR
    human([Human])
    subgraph host[Host: hemlock]
        view[loge: the web app<br/>the human's view]
        cp[regisseur<br/>tickets, rules, budgets]
        bus[mime<br/>channels, schemas, record]
        jete[jete<br/>µVM manager]
        gw[barre<br/>allowlist, credentials, log]
        subgraph vm1[µVM: worker]
            a1[Claude Code + mime CLI]
        end
        subgraph vm2[µVM: lead]
            a2[Claude Code + mime CLI]
        end
    end
    subgraph outside[Outside]
        direction TB
        internet[(Model API)]
        product[(Product repos)]
        work[(Work repo:<br/>tickets in git)]
    end

    human -- watches, writes tickets, answers --> view
    human -- reviews, merges --> product
    view -- reads; acts as the human --> cp & bus
    cp -- create, exec, destroy --> jete
    jete -- boots --> vm1 & vm2
    bus <-- events --> cp
    a1 & a2 -- vsock --> bus
    a1 & a2 -- all network --> gw
    cp -- commits --> work
    gw --> internet & product

    classDef built fill:#d1fae5,stroke:#059669,color:#064e3b
    classDef planned fill:#f3f4f6,stroke:#9ca3af,stroke-dasharray:5 5,color:#6b7280
    class jete,gw,bus,cp,view,a1,a2 built
```

</div>

<div class="text-sm opacity-80">Each µVM has exactly two ways out, both ending at a host tool that checks them.</div>

<!--
About a minute. Read it from the µVM out:
- Two ways out of a µVM: vsock to mime (messages), and the network to barre. Both on the host,
  both checked, both recorded. The way in is jete's vsock channel, host only.
- regisseur sits on the bus's events and the work repo: tickets are files in git, and every state
  change is a commit, by regisseur's GitHub App. Only regisseur writes there.
- The web app reads each tool through a narrow viewer socket (not root), and acts as the human:
  answer a question, send a note, write and queue a ticket, stop an agent. Merges stay on GitHub.
- The lead: an agent I talk to in the web app, which proposes tickets as drafts and will
  review pull requests. It holds less than a worker: read-only on GitHub, can't queue a ticket.

Source: docs/architecture.md (The picture), simplified.
-->

---

# Backup: a ticket's life

```mermaid {scale: 0.62}
sequenceDiagram
    participant H as Human
    participant R as regisseur
    participant T as jete · barre · mime
    participant A as Worker (its µVM)
    H->>R: write and queue a ticket (web app → a commit)
    R->>T: µVM, egress rules, credentials, channels
    R->>A: task, over mime, pointing at the ticket
    A->>H: question (mime) — answered in the web app
    A->>R: ready-for-review (refused if there's no pull request)
    Note over R,A: main moves: regisseur merges it in. A conflict or a review reaches the agent as a message
    H->>R: reviews and merges on GitHub (an event)
    R->>T: done: stop, revoke, remove the µVM
```

<div class="text-sm pt-1">Every transition a commit; every message in the record. The agent only codes and answers.</div>

<!--
About a minute. The point: everything that's the same every time is a rule, not a prompt.

A real one (milestone R2, ticket guide-blocked, PR #57): a merge into main was merged into the
branch by regisseur; a conflicting one reached the agent as a `conflict`; my requested change
reached it as a `review`, the fix went back to review; I merged, the ticket was done and the µVM
gone. Three turns, about 26,000 tokens.

Spawning isn't a message: no agent can start another. The lead can only *propose* a ticket; it
becomes a draft that I queue (or not).
-->

---

# Backup: known limits

- **Shared hosting.** Where barre doesn't decrypt, it checks the name in the TLS handshake, then passes bytes. A client can name an allowed site and ask the same CDN for another ("domain fronting").
- **Other ports aren't inspected.** A name allowed on port 22 can carry anything on port 22.
- **Injection through content.** Channels decide who can reach an agent, not what it can be told. Contained by egress, scoped credentials, and the human's merge.
- **One host, one human.** hemlock; one `human` endpoint. More of either is designed for, not built.
- **Not hardened, not audited.** A prototype, built in the open.

<!--
Sources: docs/design/barre.md (Known limits), docs/architecture.md (Open questions 5, 11, 12).
-->

---

# Backup: how traffic reaches barre

```mermaid {scale: 0.68}
flowchart LR
  app["µVM<br/>10.200.0.6"] --> tap["tap jete-id<br/>10.200.0.5"] --> nft{{"nftables<br/>inet jete"}}
  nft -- "redirect<br/>TCP, UDP 53" --> barre["barre<br/>10.200.0.5:15001"]
  barre -- "allowed names,<br/>credentials added" --> inet[(internet)]
  nft -. "drop: other UDP,<br/>ICMP, IPv6" .-x other[("host, LAN,<br/>tailnet, µVMs")]
```

- The kernel keeps each connection's **original destination**; barre reads it with `SO_ORIGINAL_DST`.
- A transparent proxy: the guest has no proxy settings. If barre isn't listening, nothing gets out.

<!--
For the Linux-curious. Each µVM gets a /30; per-µVM nftables chains redirect its TCP and DNS to
barre's port and drop the rest, spoofed sources included. Source: crates/jete/src/net.rs.
-->
