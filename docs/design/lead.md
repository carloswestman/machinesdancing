# The lead — design

The lead is an agent the human works with directly: it turns what the human wants into tickets,
watches them run, reviews their pull requests with evidence, and drafts the human's reviews. Today
that role is played by an assistant outside the system, on the human's laptop, with a shell on
hemlock. This design brings it inside, as a role like any other: in a µVM, behind barre, talking
over mime, with less reach than the assistant has now.

It comes with two things the human needs from the web app anyway, with or without a lead: writing
and queuing a ticket, and saying something to a running agent without waiting for its question.

It has no ballet name: tools have those, roles have plain ones (`worker`, `planner`).

This is a starting design, for review before any code.

## Scope

**Does**

- Talk with the human in the web app: the human says what they want, the lead asks what it needs
  to, and proposes tickets.
- **Propose** tickets. Each becomes a `draft`, which the human queues with one click, or edits, or
  discards. The lead never queues.
- Watch the tickets: their states, questions, blocks, pull requests.
- **Review** a pull request when it reaches `review`: read the diff, run the tests and the build in
  its own VM, take screenshots and measurements, and send the human a **review draft**: a verdict
  and the text, with its evidence.
- Keep notes across conversations, in the work repo, through regisseur.

**Does not**

- Queue a ticket, or change a ticket's state. Only the human does (principle 8, and
  [regisseur's states](regisseur.md#states): the human writes `queued` and `cancelled`).
- Merge, approve, or post a review as the human. A review draft is a message to the human; the
  human posts it on GitHub, edited or not, and that is the review that counts.
- Push to any branch, or open a pull request. It reads repos; it doesn't write them.
- Talk to a worker. No channel from `lead` to `worker` at first ([why](#security)).
- Reach the host. It has no shell on hemlock, no viewer socket and no `sudo`. What it knows of the
  system comes over mime from `system`, and from GitHub through barre, read-only.
- Install, or change a host. That stays with the human, through Ansible.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| What it is | A role, `lead`, in the instance: a µVM, a harness (Claude Code), channels, a budget, its own GitHub App. Spawned by regisseur on a ticket, like a worker. | Nothing new in how agents exist (principle 14); everything a worker is held to, it is. |
| How it lives | One **lead ticket** at a time, `role: lead`, which the human queues to start a lead and cancels to end it. It delivers messages, not a pull request (`delivers = "messages"`), so the lifecycle's pull request rows don't apply and nothing nudges it for ending a turn without `ready-for-review`. | The lifecycle already has a place for roles that deliver something else ([regisseur.md](regisseur.md#decisions)). |
| Its budget | Per day, not per life: `[roles.lead.budget] tokens_per_day`, `turns_per_day`, and `turn_minutes`. Spent, it waits until the next UTC day, saying so; it isn't blocked. | A conversation that goes on for weeks doesn't fit "30 turns over a ticket's life". |
| Tickets it proposes | `propose-ticket` to `system`, as the [planner](regisseur.md#later-and-how-it-fits) was designed: a rule writes each one as a `draft`, committed by regisseur's App. The lead can read the work repo but never writes it. | The design already had this for planners; the lead is the first role to use it. See [Writing tickets](#writing-tickets). |
| What it knows | A `status` request to `system`, answered by regisseur with what `ls` says (tickets, states, questions waiting, slots, spend), and events it subscribes to (`ticket.review`, `ticket.blocked`, a question waiting), sent by rules. Repos, pull requests and reviews through GitHub, read-only. | It reads through the interfaces agents already have: mime and barre. No viewer socket in a µVM. |
| Its GitHub App | `<instance>-lead`: contents read and pull requests read, on the product repos and the work repo. No write of any kind. | Read is all reviewing needs; a draft goes to the human, not to GitHub. |
| Review drafts | A `review-draft` message to `human`: `pull_request`, `verdict` (`approve`, `changes`, `comment`), `text`, `evidence`. Shown on the ticket in the web app with a button that copies the text and opens the pull request. | The human's review stays the human's (principle 8); the draft only saves typing. |
| Notes | `notes` to `system`: regisseur commits the body to `lead/notes.md` in the work repo, by its own App, replacing the last. A new lead's `task` includes it. | Memory across leads that the human can read and edit in git (principles 9, 15), without giving the lead the work repo. |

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
- **Rendering**: a note's prompt line is `From human, note ID (a note, not a new task: reply with
  note ID)`. The worker's skill has a "Notes from the human" section.

## Part 3: the lead

### Built (L3, part 1: an agent proposes a ticket)

Workers can propose tickets; the lead role, its budget, `status`, `notes`, `ticket-event` and the
Lead panel are later tickets.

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

### What it does in a day

1. The human opens the **Lead** panel in the web app and writes what they want ("the graph jumps
   in replay; fix it, and let me zoom"). The lead asks what it needs to, with `question`.
2. It sends `propose-ticket`; the draft appears in the panel and in the tickets view with the
   lead's name on it. The human reads it, edits it if needed, and clicks **Queue**.
3. A rule tells the lead when a ticket it proposed reaches `review` (`ticket.review`, with the pull
   request). The lead clones the branch read-only, runs the tests and the build, takes screenshots
   at a desktop width and at 400 wide, and measures what the ticket's done-when asks.
4. It sends `review-draft`. The human sees it on the ticket, with the screenshots, and posts it on
   GitHub as is, edited, or not at all. If it asks for changes, `send-review` passes it to the
   worker as today.
5. When a question waits or a ticket blocks, the lead is told, and can tell the human what it
   thinks is going on. It can't answer for the human.

### In the instance

```toml
[roles.lead]
harness = "claude-code"
delivers = "messages"
github_app = "example-lead"     # contents read, pull requests read
allow = ["github.com:443", "api.github.com:443", "registry.npmjs.org:443", "static.crates.io:443"]

[roles.lead.budget]
tokens_per_day = 5_000_000
turns_per_day = 60
turn_minutes = 60

[[mime.channels]]
from = "human"
to = "lead"
types = ["answer", "note"]

[[mime.channels]]
from = "lead"
to = "human"
types = ["question", "reply", "progress", "review-draft"]

[[mime.channels]]
from = "lead"
to = "system"
types = ["propose-ticket", "status", "notes"]

[[mime.channels]]
from = "system"
to = "lead"
types = ["task", "status", "ticket-event"]
```

Instance configuration lives outside this repo, as always; this is the shape, not a file to copy.

Workers can propose tickets too: something found outside their ticket, such as a bug next door
or a missing test, becomes a draft instead of a line in a pull request. One more channel:

```toml
[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review", "propose-ticket"]
```

### regisseur

- `delivers = "messages"`: no pull request rows, no nudge. The ticket stays `in-flight` while the
  lead runs, and ends when the human cancels it. At most one lead ticket is `in-flight`; a second
  waits.
- A daily budget, kept in the event record like the others (`turn.ended` per role and day).
- New message types it sends and reads, with schemas in `crates/regisseur/types/`:
  `propose-ticket` (`id`, `title`, `text`, `repo?`, `role?`), `status` (empty asking, `ls`'s
  answer replying), `ticket-event` (`ticket`, `event`, `pull_request?`), `notes` (`text`).
- `propose-ticket` is written as `write` from the viewer socket is, with `state: draft` always and
  `origin: "<role>:<vm>"` in the front matter (`lead:<vm>`, `worker:<vm>`), so the draft says
  where it came from. It is refused the same way, plus a cap on open drafts per role: 20 for the
  lead, 3 for each worker. A worker's drafts name its own ticket in the commit message.
- A rule, `notify-lead`, sends `ticket-event` to the lead on the events it names.

### The VM

Reviewing needs what a worker has (Rust, Node) and a headless browser for screenshots and the
measure script. The browser goes in the guest image through `build-rootfs`, from a pinned
package, so the VM doesn't download it, and barre doesn't need to allow a browser download site.
That is a new dependency of the image, so the guide that builds it says so.

Frame rates measured in a µVM are the VM's, not a laptop's. They are good for before and after on
the same VM, and the review draft says where they were taken. The human's checks on their own
laptop stay the human's.

### The web app

- A **Lead** panel: the conversation with the lead (its questions answered inline, as on a
  ticket), the drafts it proposed with Queue, Edit and Discard, and a box to write to it (`note`).
  If no lead ticket is running, a button that writes and queues one.
- On a ticket in `review`, the lead's review draft, if any, with its evidence and a **Copy and
  open the pull request** button.

## Security

The lead reads more untrusted text than any role: workers' pull requests, their messages, the
diff, the pages it screenshots. Anything it reads could carry instructions. The design assumes it
will one day follow them, and makes that harmless:

- **Everything it makes is a draft for the human.** A proposed ticket can't be queued, a review
  can't be posted, a note can't be written, except by the human's click. The web app shows a draft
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
- **The record is complete.** Every proposal, draft, note and status request is in mime's record;
  every draft written is a commit with `origin`.

The assistant outside the system has a shell on hemlock with `sudo`, and pushes to the work repo
with the human's credentials. The lead has neither. This is a step down in reach, not up.

## Milestones

| | Goal | Done when |
|---|---|---|
| L1 | Tickets from the app | The human writes a ticket in the web app, saves it as a draft, edits it, and queues it; it runs and ends in a pull request. Each change is a commit by regisseur's App saying it came from the web app. A `write` with a used id, an unknown role, or a state other than `draft` and `queued` is refused, and so is a `POST` without the token. regisseur and the form check tickets against `ticket.json`, and a ticket file that doesn't match it gets `ticket.invalid`. |
| L2 (done) | Notes | On a running ticket the human sends a note; the agent replies at the end of its turn and carries on. A note to an agent waiting for review wakes it. Both are in the Conversation and in mime's record with `via: "viewer"`. |
| L3 | A lead that proposes | The human starts a lead from the web app, describes a change, answers its questions, and queues the draft it proposes. Its daily budget is counted and, spent, it waits for the next day. A proposal with a reserved field is refused. Its notes are in `lead/notes.md`, and a new lead reads them. A worker's proposal is a draft with `origin: "worker:<vm>"`, and its fourth open one is refused. |
| L4 | A lead that reviews | On a real ticket reaching `review`, the lead sends a review draft with the tests' result, screenshots at two widths and a measurement, and the human posts it on GitHub. The worker gets it through `send-review` as from any review. |

L1 and L2 stand alone and are worth doing first.

## Open questions

1. **One lead or one per subject.** One lead ticket keeps a single conversation; separate ones per
   project would keep context smaller. One to start.
2. **Parking.** A lead waits most of the time. It keeps a µVM and a slot while it does, which is
   [regisseur's open question 1](regisseur.md#open-questions) again, sooner.
3. **How much of the record it may read.** `status` gives what `ls` gives. Reviewing a ticket's
   history (turns, blocks) may need its events too; whether `system` answers that, and how much.
4. **Notes, the human's edits.** If the human edits `lead/notes.md` in the work repo, the next
   `notes` from the lead replaces it. Whether regisseur refuses a replace over a newer human edit,
   or the lead is sent the human's version first.
5. **Posting its own reviews, later.** Its App could comment on a pull request as itself, so the
   worker hears from it without the human copying. That would make the lead's words reach a worker
   unseen by the human first, which this design avoids. Not without a reason.
6. **The browser in the image.** Chromium's size in the rootfs, and whether workers get it too (a
   worker could check its own screenshots before asking for review).
