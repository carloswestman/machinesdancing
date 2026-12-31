# The lead — design

The lead is an agent the human works with directly: it turns what the human wants into tickets,
watches them run, reviews their pull requests with evidence, and drafts the human's reviews. Today
that role is played by an assistant outside the system, on the human's laptop, with a shell on
The host. This design brings it inside, as a role like any other: in a µVM, behind barre, talking
over mime, with less reach than the assistant has now.

It comes with two things the human needs from the web app anyway, with or without a lead: writing
and queuing a ticket, and saying something to a running agent without waiting for its question.

It has no ballet name: tools have those, roles have plain ones (`worker`, `planner`).

Parts 1 and 2 are built (L1, L2), and so is all of Part 3 (L3): an agent proposes a
ticket, the lead runs in regisseur, and the web app has its tab. L4 is built too: the lead reviews
pull requests and proposes the review. The design below was revised
after building them: **a lead is as
ephemeral as a worker**, and it adds no message types ([Message types](mime.md#message-types)).

## Scope

**Does**

- Talk with the human in the web app, in the Lead tab: the human says what they want, the lead
  asks what it needs to, and proposes tickets.
- **Propose** tickets. Each becomes a `draft`, which the human queues with one click, or edits, or
  discards. The lead never queues.
- Follow the tickets it proposed: regisseur tells it when one is queued, reaches review, is done
  or blocked. It reads the work repo's tickets to know what else exists.
- **Review** a pull request when it reaches `review`: read the diff, run the tests and the build in
  its own VM, take screenshots and measurements, and send the human a **proposed review**
  (`propose-review`): a verdict and the text, with its evidence.

**Does not**

- Queue a ticket, or change a ticket's state. Only the human does (principle 8, and
  [regisseur's states](regisseur.md#states): the human writes `queued` and `cancelled`).
- Merge, approve, or post a review as the human. A proposed review is a message to the human;
  the human posts it on GitHub, edited or not, and that is the review that counts.
- Remember. A lead starts from scratch and ends when the human closes it. What it leaves is mime's
  record of its conversation and the tickets it proposed (`origin: lead:<vm>`).
- Push to any branch, or open a pull request. It reads repos; it doesn't write them.
- Talk to a worker. No channel from `lead` to `worker` at first ([why](#security)).
- Reach the host. It has no shell on the host, no viewer socket and no `sudo`. What it knows of the
  system comes over mime from `system`, and from GitHub through barre, read-only.
- Install, or change a host. That stays with the human, through Ansible.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| What it is | A role, `lead`, in the instance: a µVM, a harness (Claude Code), channels, a budget, its own GitHub App. Spawned by regisseur on a ticket, like a worker. | Nothing new in how agents exist (principle 14); everything a worker is held to, it is. |
| How it lives | **As ephemeral as a worker.** One **lead ticket** at a time, `role: lead`: the human starts it (the ticket is queued) and closes it (Stop: `cancelled`). It starts from scratch, keeps its µVM and **one of the global slots** while it runs, and is gone when it ends. It isn't parked, resumed or dismissed when idle. It delivers messages, not a pull request (`delivers = "messages"`), so the lifecycle's pull request rows don't apply and nothing nudges it for ending a turn without `ready-for-review`. | Nothing new in how agents exist. Slots measure the platform's resources, so every agent counts. Parking and resuming would be machinery for little gain. |
| Its budget | The role's, as a worker's: `[roles.lead.budget]` turns, tokens and `turn_minutes`, over the ticket's life. Spent, the ticket is `blocked`, as a worker's is. | A lead lives as long as a conversation, not for weeks. |
| Tickets it proposes | `propose-ticket` to `system`, as the [planner](regisseur.md#later-and-how-it-fits) was designed: a rule writes each one as a `draft`, committed by regisseur's App. The lead can read the work repo but never writes it. | The design already had this for planners; the lead is the first role to use it. See [Writing tickets](#writing-tickets). |
| What it knows | The work repo's tickets (`tickets/*.md`), the repos, pull requests and reviews, through GitHub, read-only. What happens to the tickets it proposed, from a rule: `notify-proposer` sends it `progress` from `system` when one changes state. | It reads through the interfaces agents already have: GitHub through barre, and mime. No viewer socket in a µVM, and no new message type. |
| Its GitHub App | `<instance>-lead`: contents read and pull requests read, on the product repos and the work repo. No write of any kind. | Read is all reviewing needs; a draft goes to the human, not to GitHub. |
| Proposed reviews | A `propose-review` message to `human`: `pull_request`, `verdict` (`approve`, `changes`, `comment`), `text`, evidence in `refs`. Shown on the ticket in the web app with a button that copies the text and opens the pull request. | A proposal, like `propose-ticket`: an action only the human authorizes. It's a type because the web app reads its fields and because it is its own permission ([Message types](mime.md#message-types)). The human's review stays the human's (principle 8). |
| Memory | None of its own. The trace is mime's record and the tickets it proposed. Project documentation and skills for the lead may come later, as files in the repos it reads. | Ephemeral like a worker; anything more is machinery the human doesn't need. |
| In the web app | A **Lead** tab: a chat. The lead ticket is how regisseur runs it, not how the human sees it, so the Tickets page shows only one line while a lead runs. | The human talks with an agent; a ticket is the wrong shape for that. |

## Writing tickets

### One writer: regisseur

Tickets stay GitHub native: a file in the work repo, and every change a commit the human can read,
review and revert. But only regisseur's App commits there. Everyone else asks it to:

- **The human,** from the web app, with `write`, `queue` and `discard` on the viewer socket
  ([Part 1](#part-1-tickets-from-the-web-app)), or by committing to the work repo directly, as now.
- **An agent,** with a `propose-ticket` message to `system`. It becomes a `draft`.

No agent's identity can write the work repo. Workers get no token for it at all, and the lead's
App only reads it. Why actions, not commits from the agents:

- **States stay the human's.** An identity that can commit a ticket can also queue it, mark it
  `done`, or change another one. Branch protection guards `main`, not what a file says.
- **Checks come before the write.** regisseur refuses a bad id, an unknown repo or role, a reserved
  field, or any state but `draft`, before there is a commit. A commit would only be checked after.
- **One writer.** regisseur's view and git can't disagree, and two writers can't race.
- **Where it came from can't be faked.** regisseur sets `origin` from the sender mime saw.
- **Any harness can do it.** It's a message, so it doesn't depend on the agent's tools or on GitHub.

A pull request per proposed ticket, merged to queue it, was the GitHub-native alternative. It
would give agents push access to the work repo, make a draft as heavy as a code change, check the
ticket after the merge, and turn Queue into a review. Not taken.

### One schema: `ticket.json`

A ticket's shape is written once, as a JSON Schema in `crates/regisseur/types/ticket.json`, like
the message types beside it. It has two parts:

- **What its author writes:** `id`, `title`, `text`, `repo?`, `role?`. `propose-ticket`'s schema
  is this part, by `$ref`. `write` on the viewer socket is this part, plus `state` (`draft` or
  `queued`).
- **The front matter:** the author's fields, plus what regisseur adds (`agents`, `branch`,
  `pull_request`, `reason`, `origin`). The state is one of
  [regisseur's states](regisseur.md#states). The reserved names (`workflow`, `stage`, `after`,
  `parent`, `priority`) and any field it doesn't name are refused.

regisseur checks every ticket file against it, with the `jsonschema` crate mime already uses, in
place of the checks `ticket.rs` makes in code now. A file that fails isn't run and gets a
`ticket.invalid` event with the reason, as today. The web app checks the New ticket form against
the same file before it sends, so the form and regisseur can't disagree. The schema can say what
a field looks like. Whether a repo or role exists is the instance's, so regisseur checks that.

## Part 1: tickets from the web app

Useful without any lead: the human writes a ticket in the app instead of in the work repo.

- **regisseur** gains `write` on its viewer socket: `{id, title, text, repo?, role?, state}`, with
  `state` `draft` or `queued` and nothing else. It refuses an id in use, in `tickets/` or archived,
  an id that isn't lowercase letters, digits and dashes, a repo or role the instance doesn't have,
  and a body over 64 KiB. It commits `tickets/<id>.md` with its App, the message saying "written
  by the human, from the web app", and records a `ticket.state` event with `by: "human"`,
  `via: "viewer"`. It also gains `queue` (a `draft` to `queued`) and `discard` (a `draft` deleted,
  in a commit that says so), both only from the viewer socket.
- **The web app** gains `POST /api/tickets` and `POST /api/tickets/:id/queue|discard`, behind the
  token and origin checks of every write. A **New ticket** form (id, title, text in Markdown with
  a preview, repo and role when the instance has more than one) saves as a draft or queues.
  Drafts are listed above the queue in the tickets view, with Queue, Edit and Discard.
- Its scope changes: "Write tickets" moves from *Does not* to *Does*, through regisseur, so a
  ticket is still a commit in the work repo by regisseur's App.

Editing a draft is a `write` to an existing draft, which regisseur allows (and nothing else in
`tickets/`): the commit is the edit.

## Part 2: saying something to an agent

Today the human can only answer a question. This adds an unprompted message, both ways.

- Two message types, in regisseur's schemas: `note` (human → role: `text`, `refs`) and `reply`
  (role → human: `text`, `refs`, with the note's id). The instance declares the channels; the
  worker's skill says to answer a `note` with a `reply` and carry on.
- mime's viewer socket allows `send` of `note` as `human`, alongside `answer`.
- Delivered as every message is, between turns ([mime.md](mime.md#delivery)): an agent mid-turn
  sees it when the turn ends; an agent waiting on a question or a review is woken by it. Nothing
  interrupts a turn. To change course now, the human stops the ticket.
- A `note` costs a turn, so it counts against the budget, and the UI says so beside the box.
- The web app: an **Ask** box on the ticket view and in the graph's side panel, for a ticket with
  an agent. Notes and replies show in the Conversation, with `via: "viewer"`.

### Built (L2, part 2: the web app)

`POST /api/note` (`{ticket, text, to?}`; refused for a bad ticket id, empty or over-16 KiB text,
a ticket with no agent, or `to` missing with several agents; mime's refusals come back with its
reason) and the **Ask box** under the Conversation on the ticket view and in the graph's side
panel. Notes and replies show in the Conversation, a reply linking to its note. Notes to the lead
(L3) and to several agents at once are not done.

### Built (L2, part 1: the bus)

Everything above except the web app and the notes to the lead (L3). What it came to:

- **Types.** `crates/regisseur/types/note.json` and `reply.json`. `text` is 1 to 16,384
  characters; `refs` are up to 16 `http(s)` URLs. A `reply`'s `note` must look like a message id
  (26 characters of Crockford base32). The schema can't tell whether the note exists: mime checks
  a body's shape, not the record. The instance adds only the two channels, `human → worker: note`
  and `worker → human: reply` ([instances.md](instances.md#format)).
- **The viewer socket** sends `answer` and `note` as `human`; `VIEWER_SENDS` is a list. A note
  still needs the channel, so an instance without it refuses the note, with the usual reason.
- **Delivery** needed no change in the runner for an agent mid-turn (it reads its inbox between
  turns) or one waiting on a question or review (it waits on its inbox, whatever the ticket's state
  is). What changed is what regisseur does around the turn:
  - A turn of notes only (`note_turn` on the agent) doesn't clear the open question: it stays
    open, and isn't nudged for not asking or sending ready-for-review again.
  - A turn of notes on a ticket in `review` puts it `in-flight` ("a note from the human") so the
    state is true while the agent works. The runner reads the workspace's `HEAD` before and after;
    if the turn ended with nothing new in it, no ready-for-review and no question, the ticket goes
    back to `review`. If it did push, the usual ready-for-review check applies (and a push with no
    ready-for-review is nudged as any is).
- **Budget.** The budget is regisseur's and the refusal is mime's, so mime's attach configuration
  gained `closed`: a type to refuse, with the reason. When an agent's turns or tokens reach its
  budget, regisseur attaches it again with `"closed": {"note": "a note costs a turn, and this
  ticket's budget of N turns is spent"}`. mime then refuses a note to it, records the refusal with
  that reason, and doesn't deliver it. This is a change from the design, which didn't say how
  mime would know. A note when one turn is left is accepted, and spends it.
- **Rendering**: a note's prompt line says it's a note, not a new task, and exactly how to answer
  it: a `reply` to human with `"note": "ID"` in its body and `--ref` the note's refs (changed after
  a worker sent a `note`, then a `reply` without `note`, before getting it right). The first
  turn's preamble says the same, and the worker's skill has a "Notes from the human" section.

## Part 3: the lead

### Built (L3, part 1: an agent proposes a ticket)

Workers can propose tickets. The lead role (part 2) and the Lead tab (part 3) build on this; of
the first design, `status`, `notes` and `ticket-event` were dropped (see below).

- **Types.** `crates/regisseur/types/propose-ticket.json` (`id`, `title`, `text`, `repo?`, `role?`,
  `additionalProperties: false`) and `proposed.json` (`ticket`, `outcome`, `reason?`). Change from
  the design: `propose-ticket`'s schema is a copy of `$defs/authored`, not a `$ref`, because mime
  gets each type's schema as a file of its own. A test keeps the two the same fields.
- **Writing.** `Op::Propose` in `author.rs` goes through the code `write` uses, so the refusals are
  the same (an id in use or seen before, an unknown repo or role, a role that doesn't deliver a
  pull request), with these differences: the state is always `draft`; an id in use is refused even
  if it's a draft (a proposal never writes over one); `origin: "<role>:<vm>"` is written;
  the commit subject is `<id>: draft, proposed by worker:<vm> on <their ticket>`. The ticket the VM
  is on is regisseur's own record of the agent; a message from a VM it doesn't know is refused.
- **`origin`** is in `ticket.json`, and out of `$defs/authored`: a `write` from the viewer socket
  that sets it is refused. A human's edit of a draft, and Queue, keep the `origin` the file has.
- **The cap.** `[roles.<role>] drafts = N`, default 3: the proposal that would make one VM's open
  drafts exceed it is refused, counted from the work repo's files.
- **`proposed`** goes to the proposer's VM by `host.send`, as `not-ready` does. It needs a channel
  the same way: an instance with `propose-ticket` for a role must carry `proposed` back, or it
  doesn't load. The runner holds a `proposed` that is the only thing waiting, so it costs no turn
  and doesn't wake an agent in review; it rides along with the next prompt. A refusal is also a
  `proposal.refused` event; a written draft is a `ticket.seen` and `ticket.state` event with `by`
  `<role>:<vm>`.
- **The web app** shows "proposed by worker:<vm>" on drafts and the ticket view, linking the ticket
  that VM is on or was on (`origin_ticket` in `ls` and `show`, found from the agents on tickets
  and the running ones; absent if the VM's ticket is gone). The form doesn't have `origin`.
- **The worker's skill** has a "Proposing a ticket" section.
- **Instance**: the channels to add are in [instances.md](instances.md#format).

### Built (L3, part 2: the lead in regisseur)

A `role: lead` ticket is written, queued and run by regisseur as this design says: `delivers =
"messages"`, one at a time, no nudge, the role's budget, its own preamble, `notify-proposer`. The
Lead tab and the rest of the web app are part 3; until then a lead is started by writing a ticket
with `role: lead` in the New ticket form, and closed with Stop. What came out differently, or that
the design left open:

- **The role's `allow` rules** in the sample above are corrected: the design had plain
  `github.com:443` and `api.github.com:443`, and no Claude credential, so regisseur would block the
  ticket (`role lead's allow rules give no credential claude`). They are the worker's, with the
  `@claude`, `@github-git` and `@github-api` credentials (`delivers = "messages"` doesn't change
  what the harness needs). The channels are as designed. `question`, `answer` and `progress` are
  regisseur's own types, with fixed schemas (`text` required): an instance names them in channels
  and can't define them.
- **What it needs to load.** A `messages` role needs `system → lead: task`, and nothing of the
  pull request's channels (`not-ready`, `ready-for-review`). An instance that enables
  `notify-proposer` needs `system → <role>: progress` for each role that may propose (that has
  `propose-ticket` to `system`); one that doesn't has no use for it, and isn't asked.
- **No branch** is how regisseur's own state says it: the agent's `branch` is empty, the ticket has
  no `branch` or `pull_request` in its front matter, and the pull request poll skips it.
- **Read-only clones** are of the repos its role lists in `[[repos]]`, each at
  `~/repos/OWNER/REPO` on the default branch, made by regisseur through `jete exec` with the lead's
  token. That token is narrowed to those repos **and the work repo**, read only: so the lead can
  read the tickets with `gh` (the work repo isn't cloned for it). This took a change to the host's
  scripts: `github-token` and `agent-credentials` take several repos of one owner, and
  `agent-credentials --read` asks for the read-only token. The App's own permissions are what stop
  a write, and `--read` is the second lock.
- **`task` for a lead** has `repos` (the clones) and `workspace` (`~/repos`), and no `repo` or
  `branch`: those two are optional now in `types/task.json`, and `repos` is new there. A worker's
  task is unchanged.
- **At most one** is counted by agents: a ticket of a `messages` role waits while another ticket of
  that role has an active agent. `regisseur ls` and `show` say `waiting: "waits for lead-1: one
  lead ticket runs at a time"`; a blocked lead (its VM kept for the human to look at) doesn't hold
  the next one back, though it still holds a slot.
- **A ticket with no `role`** goes to the one role that delivers a pull request, so adding a lead to
  an instance doesn't make every old ticket ambiguous. A lead is only for `role: lead`. The role
  choices the web app reads (`ls`'s `choices`) now list every role, each with `delivers`.
- **Proposals for a lead.** A `propose-ticket` that names a `messages` role is refused (only the
  human starts a lead): a lead that could start another lead would be a way round the one-at-a-time
  and the human's click. The human's own `write` takes it.
- **`notify-proposer`** is recorded as `proposer.notified` events. It runs at the end of each pass,
  from the `ticket.state` events of that pass (and `ticket.discarded`, which carries the draft's
  `origin` since the file is gone), so a restart between the change and the end of the pass loses
  that one message: it isn't retried. A proposer that is blocked is told nothing either (its turns
  are over). The sentences are `X is queued`, `X is in review: pull request #N`, `X is done: pull
  request #N was merged`, `X is blocked: <reason>`, `X is cancelled: <why>` and `X is discarded: the
  human threw the draft away`; `refs` has the ticket's file URL (not for a discard: there is none)
  and its pull request.
- **Its budget**: nothing new. A spent budget blocks it as a worker's, and mime refuses a `note`
  with the reason (the `closed` attach of L2), so the lead's channels must carry `note`.
- **Tests** are in `crates/regisseur/src/serve/lead_tests.rs`: the real `Regisseur` on a fake host
  (a script for `sudo`) and a work repo on disk in place of GitHub's.

### Built (L3, part 3: the lead in the web app)

> The Lead tab described here was replaced by the Messages console ([rooms.md](rooms.md#built-r3-part-2)): `/lead` redirects to `/messages`, the Tickets page lists a lead as any ticket, and its proposed tickets are on its ticket page.

The Lead tab, the Tickets line and the Graph, as the design above says. How, and what came out
differently ([the guide](../guides/web-app.md#the-lead-tab-lead) is for using it):

- **The tab** (`/lead`, between Graph and Tickets; `web/src/components/Lead.tsx`, pure parts in
  `web/src/lead.ts`). The lead is the open ticket whose role delivers `messages` (`delivers` in
  `ls`'s `choices`, which part 2 already gave). Start writes `{id: lead-MMDD-HHMM (UTC), title: the
  first line, text, role, state: "queued"}` through the same `POST /api/tickets` the form uses; the
  tab says "Starting the lead…" until the list has the ticket. The conversation is `Chat` with the
  note box (`AskBox`, `POST /api/note` to the lead's `role:vm`), through a hook shared with the
  ticket view (`useConversation`). The tickets it proposed are those whose `origin` is `<role>:<vm>` of the lead's
  agent, in any state (drafts first, then open, then finished: `finished` in `ls` carries `origin`). Close is `StopButton` with its own words.
- **The Tickets page** leaves the running lead (queued or in flight) out of the open list and
  shows "Lead running · open". `finished` in `ls` now carries each ticket's `role` (it hadn't), so
  a finished lead has its `lead` chip.
- **The Graph.** The `system` hub reads "regisseur (control plane)" (two lines on the canvas, as
  barre's is) and in the list and the panel, which says it speaks as `system`; its id is still
  `system`. A lead has a second outline inside its box in its state's colour, and "lead" before its
  state word; the list has a `lead` chip. **A fix on the way:** the graph took only `worker:<vm>`
  for an agent's endpoint, so a lead's messages made no edges; any `ROLE:VM` is one now, and an
  agent known only from its messages takes its role from them.
- **Conversation**: `system` stays, with the title "system: regisseur, the control plane" (and
  the words for a screen reader).
- **Tests**: `web/src/lead.test.ts` and `web/scripts/lead.test.ts` (in a DOM), and two in
  `graph.test.ts`. Screenshots are the reviewer's: a worker has no browser.

### Built (L4, part 2: the lead reviews)

Part 1 (`l4-browser`) gave the image Chromium and `web/scripts/shoot.mjs`. Part 2, as built:

- **`propose-review`** (`crates/regisseur/types/propose-review.json`, a regisseur type like
  `propose-ticket`): lead → human, `pull_request` (a pull request URL), `verdict` (`approve`,
  `changes`, `comment`), `text` (Markdown, 1 to 65536 characters) and nothing else: no `head`, the
  text says which commit it reviewed. The refs are the pull request and the ticket's file URL. It's
  a proposal: nothing is posted on GitHub, and nothing goes to the worker. An instance's channel
  `lead → human` names it like any type; nothing else in regisseur changes.
- **When it reviews.** The lead's preamble (`lead_preamble`) and the mime skill's "Reviewing a pull
  request" say what to do on the `progress` that says a ticket it proposed is in review: fetch the
  branch into its read-only clone and check it out, read the ticket and the diff, run what the
  done-when names, for a web change `npm run build` and `scripts/shoot.mjs` at 1280 and 390 and look
  at the PNGs, then send `propose-review` and say what it couldn't check. It doesn't review the same
  commit twice. This is the lead's judgement, not a rule: regisseur doesn't track it.
- **Evidence is text.** The screenshots are for the lead's own eyes. The review's text says what it
  ran and the results, what it saw at each width, and what it couldn't check. Images don't leave the
  VM: not over mime, and not committed to a repo. Moving them was weighed and dropped (December
  2026): an image from an agent is untrusted input to the human's browser, and a picture reads as
  proof more readily than text, which invites checking. The human's reviewer checks pages
  independently, against the real instance.
- **The web app.** On the ticket view of a ticket in `review`, the lead's latest review of it (the
  latest `propose-review` whose refs name the ticket's file, or whose pull request is the ticket's):
  the verdict as a chip, the text rendered as Markdown, when it was sent and the commit if the
  text names one, and **Copy and open the pull request** (copies the text, opens the page in a new
  tab). It's also a Conversation line with the chip, and a line under the ticket in the Lead tab.
  The conversation API (`/api/tickets/:id/messages`) includes a `propose-review` that names the
  ticket's file in its refs, since the lead isn't one of the worker ticket's agents. Code:
  `web/src/review.ts` (pure, with the button's `copyAndOpen`), `components/Review.tsx`.
- **Type in screenshots.** The image gains `fonts-dejavu-core`, so `system-ui` and `sans-serif`
  resolve to a proportional font with "✓" (before, every page rendered in Liberation Mono: check
  with `fc-match system-ui`). `shoot.mjs` leaves the stream requests pending instead of aborting
  them, so the header shows the app connected.
- **The instance** gains `propose-review` in `lead → human`'s types (instances.md and the
  guide say how); no instance's configuration is in this repo.

### What it does in a day

1. The human opens the **Lead** tab and writes what they want ("the graph jumps in replay; fix
   it, and let me zoom"). That writes and queues a lead ticket with the text as its task. The lead
   reads the code and the tickets, and asks what it needs to, with `question`.
2. It sends `propose-ticket`; the draft appears in the Lead tab and in the tickets view with
   "proposed by lead:<vm>". The human reads it, edits it if needed, and clicks **Queue**.
3. `notify-proposer` tells the lead, with `progress`, when the ticket is queued, and again when it
   reaches `review` with its pull request. The lead clones the branch read-only, runs the tests
   and the build, takes screenshots at a desktop width and at 390 wide (to look at itself), and runs what the
   ticket's done-when asks (L4).
4. It sends `propose-review`. The human sees it on the ticket, with the evidence as text, and posts it on
   GitHub as is, edited, or not at all. If it asks for changes, `send-review` passes it to the
   worker as for any review.
5. The human talks with it throughout with notes (each costs a turn), and closes it when done.

### In the instance

The lead is a role and channels, with types that exist already:

```toml
[roles.lead]
harness = "claude-code"
delivers = "messages"
github_app = "example-lead"     # contents read, pull requests read
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api", "registry.npmjs.org:443", "static.crates.io:443"]
drafts = 20

[roles.lead.budget]
turns = 60
tokens = 10_000_000
turn_minutes = 60

[[mime.channels]]
from = "human"
to = "lead"
types = ["answer", "note"]

[[mime.channels]]
from = "lead"
to = "human"
types = ["question", "reply", "progress", "propose-review"]

[[mime.channels]]
from = "lead"
to = "system"
types = ["propose-ticket"]

[[mime.channels]]
from = "system"
to = "lead"
types = ["task", "proposed", "progress"]
```

and `notify-proposer` among `[regisseur]`'s rules. Instance configuration lives outside this repo,
as always; this is the shape, not a file to copy. `answer` and `progress` are regisseur's own types, named in channels as for any role.

### regisseur

- `delivers = "messages"`: no branch, no pull request rows, no ready-for-review, no nudge. Its
  workspace has read-only clones of the repos its role lists, on their default branch. A turn
  ends and it waits for its next message. The ticket stays `in-flight` until the human stops it.
  At most one ticket of a `messages` role is `in-flight`; a second waits.
  `regisseur check` doesn't ask it for the `review` or `conflict` channels the pull request rules
  (`send-review`, `update-branches`) use; only `notify-proposer` (`progress`) feeds it, when it proposes.
- Its own preamble: it talks with the human and proposes tickets; it can't push, merge or change a
  ticket's state; it reads the repos and the work repo's tickets; it asks with `question` and
  answers a note with a `reply`.
- `propose-ticket` as built in part 1, with `origin: "lead:<vm>"` and its own cap.
- A rule, **`notify-proposer`**: on `ticket.state` of a ticket with `origin` (queued, review, done,
  blocked, cancelled, and a draft discarded), it sends that VM, if it's still running, a `progress`
  from `system`: a sentence saying what happened, with the ticket and its pull request in `refs`.
  It works for any proposer; an instance enables it like any rule, and needs the channel.

### The VM

**Built (L4, part 1: the browser).** The image has `chrome-headless-shell` from Chrome for
Testing, in `/opt/chromium`, from a pinned version and sha256 (`CHROMIUM_VERSION`, recorded in the
manifest), with its libraries and `fonts-liberation`; `CHROMIUM` is set for the agent
(`harnesses/claude-code.toml`). `web/` has `playwright-core` as a devDependency (the library, no
download) and `scripts/shoot.mjs`, which serves `web/dist`, answers `/api/*` from a fixture file
or the generated day, and writes PNGs at 1280 and 390. The `seeing-a-page` skill tells agents how
to use it and `measure.mjs`. Workers get all of it: the image is shared. The image can't be built
in a VM, so the human builds it and the reviewer runs `shoot.mjs` and `measure.mjs --steady` in a
VM from it.

Reviewing (L4) needs what a worker has (Rust, Node) and a headless browser for screenshots and the
measure script. The browser goes in the guest image through `build-rootfs`, from a pinned
package, so the VM doesn't download it, and barre doesn't need to allow a browser download site.
That is a new dependency of the image, so the guide that builds it says so.

Frame rates measured in a µVM are the VM's, not a laptop's. They are good for before and after on
the same VM, and the proposed review says where they were taken. The human's checks on their own
laptop stay the human's.

### The web app

- **A Lead tab**, in the nav between Graph and Tickets, laid out as a chat (now the Messages console, [rooms.md](rooms.md#built-r3-part-2)):
  - With no lead running: one box, "What do you want to work on?". Sending it writes and queues
    a lead ticket (an id like `lead-1203-2031`) with the text as its task.
  - With one running: the conversation fills the page. The human writes at the bottom (each
    message a `note`); replies and questions come inline, and questions are answered in place.
  - Beside it, the drafts this lead proposed, each opening its reading view with Queue, Edit and
    Discard.
  - **Close**: Stop, behind a confirmation.
- **The Tickets page** doesn't list the running lead among open tickets: one line at the top,
  "Lead running", links to the tab. Finished leads stay under Finished with a `lead` chip, and
  open to their whole conversation.
- **The Graph** draws the lead as an agent like any other, with its own look and label, and its
  messages as edges.
- **On a ticket in `review`** (L4), the lead's proposed review, with its evidence and a **Copy and
  open the pull request** button.

## Security

The lead reads more untrusted text than any role: workers' pull requests, their messages, the
diff, the pages it screenshots. Anything it reads could carry instructions. The design assumes it
will one day follow them, and makes that harmless:

- **Everything it makes is a proposal for the human.** A proposed ticket can't be queued and a
  proposed review can't be posted, except by the human's click. The web app shows a draft
  exactly as it will be written, front matter included, before Queue.
- **A proposal is narrow.** `id`, `title`, `text`, and an existing `repo` and `role`, as
  `ticket.json` says. No `state`,
  no reserved field, no `after` or `priority` until they exist and are designed for it. regisseur
  checks it, not the lead.
- **No lead-to-worker channel.** A lead that could message a worker could pass on an injection, or
  stand in for the human's review. Its review reaches the worker only as the human's review on
  GitHub. When a reviewer role comes ([regisseur.md](regisseur.md#later-and-how-it-fits)), that
  will be designed on its own.
- **Read-only everywhere.** Its App can't push; barre gives it no other credential; it has no host
  access. A compromised lead can read what it could already read and send messages to the human
  and to `system` on its channels.
- **A worker's proposal is a draft too.** A worker reads untrusted text as the lead does; what it
  proposes waits for the human like the lead's, with its own lower cap.
- **The record is complete.** Every proposal, note, reply and question is in mime's record;
  every draft written is a commit with `origin`.
- **It adds no message types to grant.** Its channels use the types workers already have, plus
  `propose-review` in L4. A lead is a sandboxed agent under the same rules as a worker: barre's
  egress, mime's channels, the instance's configuration.

The assistant outside the system has a shell on the host with `sudo`, and pushes to the work repo
with the human's credentials. The lead has neither. This is a step down in reach, not up.

## Milestones

| | Goal | Done when |
|---|---|---|
| L1 (done) | Tickets from the app | The human writes a ticket in the web app, saves it as a draft, edits it, and queues it; it runs and ends in a pull request. Each change is a commit by regisseur's App saying it came from the web app. A `write` with a used id, an unknown role, or a state other than `draft` and `queued` is refused, and so is a `POST` without the token. regisseur and the form check tickets against `ticket.json`, and a ticket file that doesn't match it gets `ticket.invalid`. |
| L2 (done) | Notes | On a running ticket the human sends a note; the agent replies at the end of its turn and carries on. A note to an agent waiting for review wakes it. Both are in the Conversation and in mime's record with `via: "viewer"`. |
| L3 (done) | A lead that proposes | **Part 1 (done):** a worker's proposal is a draft with `origin: "worker:<vm>"`, its fourth open one is refused, and a proposal with a reserved field is refused. **Part 2 (done), regisseur:** a `role: lead` ticket runs with read-only clones and no branch, isn't nudged, stays `in-flight` until stopped, one at a time; its proposals are drafts with `origin: "lead:<vm>"`; `notify-proposer` tells it when they're queued and in review. **Part 3, the web app (done):** the human starts a lead from the Lead tab, describes a change, answers its questions, queues the draft it proposes, and closes it; the Graph shows it, and Tickets has one line for it. |
| L4 (done) | A lead that reviews | On a real ticket reaching `review`, the lead sends `propose-review` with the tests' result, what it saw at two widths (its screenshots stay in its VM) and a measurement, and the human posts it on GitHub. The worker gets it through `send-review` as from any review. |

L1 and L2 stand alone and are worth doing first.

## Open questions

1. **One lead or several.** One at a time to start. Several (one per subject) would keep context
   smaller, at a slot each.
2. **Posting its own reviews, later.** Its App could comment on a pull request as itself, so the
   worker hears from it without the human copying. That would make the lead's words reach a worker
   unseen by the human first, which this design avoids. Not without a reason.
3. ~~**The browser in the image.**~~ Answered (L4, part 1): `chrome-headless-shell` and
   its libraries go in the image (the build prints the files' total, so the size is read off a
   build), and workers get it too: the image is shared, and a worker can check its own page before asking for
   review.
4. **Documentation and skills for the lead.** What it should read first about the project, and
   whether that's a skill in the image or files in the repos.

Resolved: parking (it isn't parked: it ends), how much of the record it reads (tickets from the
work repo, and `notify-proposer`), and notes (none).
