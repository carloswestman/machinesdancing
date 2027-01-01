# Rooms — design

mime has one way to talk today: a message from one endpoint to another, allowed by a channel
between their kinds (a role, `human`, `system`). Every conversation is between two parties. When a
third needs to follow it, as a lead following a worker's questions on a ticket
([lead-assists.md](lead-assists.md)), the only way is code that copies messages to it. That code
has to decide who the third party is ("the lead"), so a role leaks into the platform and breaks
with two of them.

This design adds a second way: **rooms**. A room has members, and each member has rights: what it
may post, whether it reads, and which posts wake it. mime enforces the rights. regisseur decides who
joins which room, from the instance.

**Rooms are for conversation; direct messages are for the control plane.** Every ticket has a
room, a lead's included, and every conversation the human has with an agent is in one. Direct
messages stay for what regisseur and an agent say to each other at fixed steps of the lifecycle.

## The primitives

| | What | Who decides |
|---|---|---|
| **Direct message** | One endpoint to another, allowed by `[[mime.channels]]`: the work contract between `system` and an agent. | The instance's channels, as today. |
| **Room** | A named conversation. A post goes to every member that reads. | mime holds the rooms and checks each post against the sender's rights. |
| **Membership** | An endpoint in a room, with `post` (the types it may post), `read` (it gets the room's posts) and `wake` (the types that start a turn for it). | regisseur, from the instance's room templates: it creates rooms, and adds and removes members as tickets and agents come and go. |

No role is special to mime or to regisseur. A lead that follows a ticket is a member that reads and
is woken by questions, and can't post: it can't reach the worker because mime refuses its post,
not because a prompt asks it not to.

## In the instance

A room template says, for the tickets of some roles, who is in each ticket's room. The room is
`ticket:<id>`:

```toml
[[mime.rooms]]
for = ["worker"]                       # tickets of these roles
members = [
  { who = "agent",    post = ["question", "progress", "reply"], wake = ["answer", "note"] },
  { who = "human",    post = ["answer", "note"] },
  { who = "proposer", read = true, wake = ["question"] },
]

[[mime.rooms]]
for = ["lead"]                         # the lead's conversation with the human
members = [
  { who = "agent", post = ["question", "progress", "reply", "propose-review", "propose-answer"], wake = ["answer", "note"] },
  { who = "human", post = ["answer", "note"] },
]
```

- **`for`**: the roles whose tickets get this template. Each role is in at most one.
- **`who`**: `agent` (the ticket's own agents), `human`, `proposer` (the running agent that proposed
  the ticket, from its `origin`), or a role's name (every running agent of that role).
- **`post`**: types the member may post. Posting implies reading.
- **`read`**: gets the room's posts without posting.
- **`wake`**: of the types it reads, those that start a turn for it. The rest wait in its inbox and
  are handed over with its next turn. Default: none.

regisseur checks the templates at load: every type exists, each `who` is a role or one of the
three words, no role is in two templates' `for`, and nothing gives `system` a membership (system
speaks by direct message).

`[[mime.channels]]` stays for the control plane: `task`, `ready-for-review`, `not-ready`,
`review`, `conflict`, `proposed`, the system's `progress`, and `propose-ticket` to `system`. These
are closer to calls than to conversation: code sends and reads them at fixed steps, one to one
between regisseur and a VM. As rooms they would need a room per agent with `system` in it, which is
bookkeeping for nothing. They show in a ticket's timeline, not as chat.

Everything else is in rooms. Proposals to the human (`propose-review`, `propose-answer`) are posts
in the proposing agent's own ticket room, with `refs` naming the ticket and pull request they are
about. The channels between agents and `human` go away for an instance with templates.

## In mime

**Addresses.** A room is `room:<name>`, as in `mime send question --to room:ticket:fix-login`.
`mime rooms` in a VM lists the rooms it's in and what it may post to each. `mime types` shows the
same.

**Control socket**, for regisseur:

```bash
sudo mime room create ticket:fix-login
sudo mime room join ticket:fix-login worker:330789ce --post question,progress,reply --wake answer,note
sudo mime room join ticket:fix-login human --post answer,note
sudo mime room join ticket:fix-login lead:9a1c02ef --read --wake question
sudo mime room leave ticket:fix-login lead:9a1c02ef
sudo mime room close ticket:fix-login          # no more posts; the record keeps it
sudo mime room ls                               # rooms, members, rights
```

Each call is idempotent (joining with the same rights again changes nothing), so regisseur can
reconcile memberships on every pass, as it reconciles VMs.

**A post** is checked like a message today: the sender must be a member with the type in its
`post`, and the body must match the type's schema. It's recorded once, with `to: "room:<name>"`, and
a copy goes into the inbox of every member that reads, other than the sender. Each copy carries
`wake: true` or `false` for that member. A refused post is recorded with its reason.

**Asks** work as today. A `question` posted to a room by an agent makes that agent wait on the
human. An `answer` in the room clears it. With two open questions in one room, the answer names the
question it answers (`re`, a message id); with one, it needn't.

**Storage.** Rooms and memberships are kept in `/var/lib/mime/NAME/rooms/<name>.json`. They outlive
VMs, so unlike attachments they survive a reboot. A member that is detached stays in the room
until regisseur removes it, and gets nothing meanwhile.

**The viewer socket** gains `rooms` (every room, its members and their rights) and lets `send`
address a room. As now, only as `human`, and only the types the human's membership allows.

**The relay** needs nothing: rooms live in the home bus, and a relayed VM reaches it as before.

## In regisseur

- **Rooms per ticket.** When a ticket's first agent starts, regisseur creates its room from the
  template and adds the members. When an agent stops, it leaves. A `proposer` that is running
  joins, and leaves when it stops; a lead started later doesn't inherit another's tickets, as with
  `notify-proposer`. When the ticket is done or cancelled, the room is closed.
- **Reconciled.** Each pass compares what mime has with what the template and the agents say, and
  joins or leaves to match. A restart of either side heals on the next pass.
- **Waking.** The runner reads each message's `wake`. A turn starts only for a waking message.
  Others wait and join the next turn's prompt.
- **The contract.** The generated instructions say which rooms the agent is in, what it may post
  to each, and its direct-message types. As today, no instance prompt is needed to grant or deny
  anything.

## In the web app

**Messages** replaces the Lead tab. It is one console for every conversation the human can see:

- **A list** on the left: the rooms the human is in, leads' and workers' alike. Each says when it waits on the human (an open question, a
  proposal) and when it last moved. Waiting first.
- **The conversation** on the right, with a box that offers only the types the human may post
  there. Proposals show inline with their buttons ([lead-assists.md](lead-assists.md)).
- **New conversation** starts a lead: it writes the lead's ticket, as the Lead tab's start does
  today, and opens its room.

A lead is an agent with a ticket like any other. It's in Tickets and the Graph, and its ticket page
shows its room, as a worker's does. The ticket view's chat is the ticket's room, beside the system's
messages to its agents in the timeline. The graph's side panel shows the same room.

## What it replaces

- **`copy-to-lead`** (A1 as first built, #238) isn't needed. A1 becomes the template's
  `proposer` member: it reads, wakes on `question`, and can't post. It sees posts as they're made,
  not when the worker's turn ends.
- **Channels between agents and `human`**, the worker's and the lead's, become ticket rooms. An instance
  without a room template keeps working with channels, so instances move over when they choose.

## What stays true

- **Deny by default.** No membership, no reading. No `post` right, no posting. A role in no room
  and with no channels can say nothing.
- **Agents never talk to each other unless the instance says so.** A template where two agents may
  both post to one room is a decision in the instance repo, reviewed like code, as an
  agent-to-agent channel is today.
- **One record.** Every post and direct message is a line in mime's record. The record is the
  conversation.

## What it isn't

A chat app. Rooms carry the same typed messages as direct messages, and each post is a permission
checked against a member's rights, not free talk. No threads, reactions, presence, search,
attachments or typing indicators: what the human needs to read a conversation is the web app's job,
and what an agent may say is the instance's. A feature belongs here only if code reads it or it
needs its own permission, the same test as a message type.

## Costs

- **Turns.** Every waking post starts a turn for each member it wakes. `wake` is narrow by default
  (nothing), and a template says what's worth a turn.
- **Injection.** A reading member gets other members' text in its prompt. That's the point, and the
  rights bound it: a member that only reads can only propose to the human.
- **Size.** The largest change to mime since it was built. It is additive: channels stay, and rooms
  come in steps.

## Milestones

| | Goal | Done when |
|---|---|---|
| R1 | Rooms in mime | Create, join, leave and close on the control socket, each idempotent; posts checked against the sender's rights and the schema; a copy in each reading member's inbox with its `wake`; refused posts recorded; asks set and cleared in a room; rooms and memberships survive a restart and a reboot; `mime rooms` in a VM; the viewer's `rooms` and room `send`. Tests on the real bus. |
| R2 | Ticket rooms from regisseur | With a template, a ticket's room is made when its first agent starts, with the template's members; agents and the proposer join and leave as they start and stop; memberships are reconciled after a restart; the runner starts a turn only for waking messages; the contract names the agent's rooms. An instance without a template is unchanged. |
| R3 | Messages in the web app | The Messages console replaces the Lead tab: the list of rooms, waiting first; the conversation with a box limited to the human's types; New conversation starts a lead. The ticket view and the graph's panel read the room. |

Then [lead-assists.md](lead-assists.md)'s A1 is a template change in each instance, and A2's
`propose-answer` is a post in the lead's room, with its buttons in the console.

## Built (R1, part 1)

Rooms in mime's bus: store, control ops and CLI, posting with checks and copies, `mime rooms`,
`mime types`, `re`. See [mime.md](mime.md#rooms). Different from the design above:

- A detached member gets no copies, as designed (checked per post; a post made while it was
  detached is not delivered later).
- `mime types` also lists a VM's room posts in `send` (with `to: "room:NAME"`), so
  `mime types TYPE` works for them.
- The human has no schemas of its own: its post is checked against those of the room's member
  VMs that have the type.
- `re` is carried on direct messages too; mime only checks that it has a message id's shape.
- Not built: the viewer's `rooms` and room `send`, and asks in rooms (part 2, regisseur).

## Built (R2, part 1)

regisseur makes ticket rooms from the instance's templates: the checks at load, the rooms and
their members reconciled each pass, and the contract's sentences. See
[regisseur.md](regisseur.md#ticket-rooms). Different from the design above:

- A blocked agent leaves its room (it is stopped); a parked one stays.
- A `who` named twice in one template is refused.
- A ticket's room is made when its first agent exists, from the role of its agents.
- Not built: the web app (R3).

## Built (R2, part 2)

The runner and the asks, in [regisseur.md](regisseur.md#ticket-rooms):

- A turn starts only for a direct message or a room copy with `wake: true`. A `wake: false` copy
  stays in `pending` and in mime's inbox (unacknowledged) until a turn takes it, and rides in that
  turn's prompt in order; a waking message's turn takes everything pending.
- A room `question` makes the agent wait on the human; `waiting_for_human` points at the oldest
  open one. The human's `answer` clears it, woken or not (it wakes if the agent's membership says
  so). With two or more open, an answer must name one with `re`. Chosen: an answer without `re`
  then closes nothing (regisseur's view of the wait; the agent still receives it), as does one
  whose `re` is another agent's question. Only the human's `answer` posted to a room closes a
  room question.
- A turn started by another waking post doesn't end the wait or count as a missing question.

## Followers

A lead follows the tickets it proposed: it is their `proposer`, so it reads their rooms, is woken
by their questions, and hears what became of them (`notify-proposer`). A ticket the human wrote has
no proposer, so no lead follows it, even when the human would like one to review it. **A follower**
is a lead the human attaches to such a ticket, after the fact.

- **Recorded on the ticket.** `followers`, a list of lead ticket ids in the ticket's front matter
  (`types/ticket.json`, next to `origin`): `followers: [lead-1231-0651]`. A follower is the running
  agent of that lead ticket; when the lead ticket ends, it follows nothing, and the entry can stay as
  a record. At most three per ticket. Like `origin`, set by regisseur on the human's action, never by
  an author, and committed to the work repo as the human's change.
- **The human's action.** A viewer operation, `follow` / `unfollow` with the ticket and the lead
  ticket. regisseur refuses a lead ticket that isn't of a role that delivers `messages`, isn't
  running, or is the ticket itself, and a ticket that's done or cancelled.
- **In the room.** The template names it as it names the proposer: `who = "follower"`, with its own
  rights (typically the proposer's: reads, woken by `question`, posts nothing). The reconcile pass
  joins and removes followers as it does the other members; an instance without a `follower`
  member in its template takes the action and records it, and `regisseur check` warns that it has no
  effect there.
- **The news.** `notify-proposer` also tells each running follower what became of the ticket
  (queued, in review with its pull request, done, blocked, cancelled), so a following lead reviews it
  when it reaches review, as it would its own. A lead attached to a ticket already in review (or
  blocked) is told at once, once, as if it had been there (recorded `proposer.notified`, `why: "attached"`).
- **The contract.** A role that may be a follower (a `messages` role named by a template's
  `follower` member) is told, as the proposer is: "You read room:ticket:ID of each ticket you
  follow, while it runs: you can't post there."
- **In the web app.** The conversation's header, ends the members line with a small **+ lead**
  and the running leads to choose from, and the lead's name with a way to stop following. The lead's
  own conversation lists the tickets it follows beside those it proposed.

| | Goal | Done when |
|---|---|---|
| F1 | Followers | `follow`/`unfollow` write `followers` on the ticket with the checks above; the reconcile joins a running follower with the template's `follower` rights and removes it when unfollowed or when its lead ticket ends; `notify-proposer` tells followers; the contract sentence; `check`'s warning; the web app's Follow with. Tests on the real `Regisseur` with the fake host, and the real-bus test (`tests/rooms_bus.rs`) extended with a follower. |

## Built (F1)

Followers, as designed above: `followers` in `types/ticket.json` (at most three, unique, set only by
regisseur; refused from authors and `propose-ticket`), the viewer's `follow` / `unfollow`
`{ticket, lead}`, `who = "follower"` in templates, the reconcile's membership, `notify-proposer`'s
news to followers, the contract sentence (and the follower types in the attach config), `check`'s
warning, and the web app's Follow with. Different from the design above:

- The viewer socket's `follow` already streams events, so the ops are `add-follower` and
  `remove-follower` (viewer-only); `follow` stays the stream, whatever it carries. The web
  routes are `/follow` and `/unfollow`.
- `remove-follower` checks only the ticket (not finished); the lead needn't be running, so a stale entry
  can always be removed. `follow` checks the lead as designed.
- A human's edit of a draft keeps its `followers`, as it keeps `origin`.
- `regisseur check --work` prints the warning per ticket that has followers where its template has
  no `follower` member (check can't know of followers without the work repo).
- A messages role gets the `notify-proposer` channel check (system to it carrying `progress`) when
  any template has a `follower` member, as a proposing role does.
- `ls` gives a ticket its `followers`, and a lead the `follows` list (open tickets that name it).
- Each change is an event, `ticket.followers`.

## Open questions

1. **Several agents on one ticket.** Today it's one at a time. With more, `re` on answers will
   matter more, and the room's membership could include past agents as readers.
2. **Backlog for readers.** A reader that isn't woken can pile up posts. If its prompts grow too
   long: a cap per turn, or a summary from the system.
3. **Rooms beyond tickets.** An instance-wide room for announcements, or one per lead and its
   tickets. Not until a need shows; the template's `name` leaves room for it.

## Built (R1, part 2)

The viewer socket has `rooms` (every room, as `room ls`) and `send` to `room:NAME` as `human`,
recorded `via: "viewer"`, checked as any post: the human's membership decides which types, not
the viewer's `answer`/`note` list, which still holds for direct sends. `re` passes through on
viewer sends. See [mime.md](mime.md#the-viewer-socket).

## Built (R3, part 1)

The web app reads and posts in rooms: `GET /api/rooms`, `GET /api/rooms/:name/messages` and
`POST /api/rooms/:name/messages`, the ticket view's chat and boxes, and the graph panel (the same
conversation). See [web-app.md](web-app.md#the-api). Different from the design above:

- A room waits on the human for its oldest ask that no later `answer` closes: a `question`, or any
  `propose-…` post. A proposal has no other sign of being acted on in the record, so an `answer`
  (by `re`, or the earlier ones if it names none) is what closes it; a `note` doesn't.
- Until regisseur's `waiting_for_human` points at a room's question (R2, part 2), the app sets it
  on the ticket's agent from the room's `waiting`.
- With a room, the ticket's chat shows only the system's direct messages besides the room's posts.
- Not built here: the Messages console that replaces the Lead tab, and New conversation (part 2, below).

## Built (R3, part 2)

The Messages console replaces the Lead tab ([web-app.md](web-app.md#the-views)). Different from the
design above:

- **The list is answered from what the app holds.** `/api/rooms` asks mime only for `rooms`; each
  room's last post and open asks are folded from mime's record on start and from `follow`
  afterwards (the metrics' reader, `State::fold_mime`), and `room_waits` works them out from the
  asks and the human's answers it keeps. The record read on start is the metrics' 30 days, so an ask
  older than that is not seen. `/api/rooms/:name/messages` still reads the record.
- A conversation is addressed by its ticket's id (`/i/<inst>/messages/<id>`); only ticket rooms are
  listed (no other room exists yet). A lead ticket with no room is listed as its direct conversation,
  so an instance without templates loses nothing; when its room appears it is the same entry.
- A direct conversation has no "last moved" in the ticket list, so it sorts after rooms that have one
  (by its ticket's finish or its agent's parking if it has them).
- Closed rooms of finished tickets, and finished leads' direct conversations, are hidden until "Show
  closed".
- Moved: the Lead tab's "Tickets it proposed" is on the lead's ticket page; its state and slot line are
  in the conversation's header; its Close is the ticket page's Stop (the Lead tab's Close was the same
  Stop with its own words); the Tickets page no longer has "Lead running" (a lead is a card like the others).
- `/lead` redirects to `/messages`.

## Built (rooms-gaps)

- A type closed to a VM (`"closed": {TYPE: REASON}` in its attach, e.g. `note` once an agent's budget
  is spent) is enforced in rooms too: `check_room` refuses a post of that type when it is closed for a VM
  member of the room, other than the sender, that the type would wake (it has the type in `wake`), with
  that VM's reason; the refusal is recorded. A reader the type doesn't wake still gets its copy. Other
  types (`answer`) still go.
- `regisseur check` counts room rights: a type a role may post, or reads (the posts of other members,
  when it can read), in any template it is in (its own `agent`, its role name, `proposer` for a role
  that proposes) is sendable or receivable, so it no longer warns "has no channel" for it.
