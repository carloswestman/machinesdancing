# Conversations and the planning board — design

Since rooms ([rooms.md](rooms.md)), every conversation is a ticket's room, a lead's included, and
the web app shows each one twice: in **Messages**, as a thin chat beside the list, and on the
**ticket page**, as the same chat with a timeline and the ticket's facts. Messages lacks the
context; the ticket page duplicates the conversation; and the lead, which is a conversation to the
human, shows up as a ticket. This design gives each conversation one view, and each tab one job.

## Two tabs, two jobs

| Tab | Its job | What it shows |
|---|---|---|
| **Messages** | Follow and talk | Every conversation, the ones waiting on the human first, and the conversation view beside the list. |
| **Tickets** | Plan the work | Drafts to queue, edit or discard; the queue in order; what's running; what's done; New ticket. No conversation lives here: a ticket opens its conversation in Messages. |

Graph, Dashboard and Instance are unchanged. The Graph's side panel stays compact and links to
the conversation.

## The conversation view

**The order, one rule** (the web app follows it everywhere): **a conversation reads like a chat**: oldest
at the top, newest at the bottom, opened scrolled to the newest, with the box to write in under it. The
thread follows a new item only when the reader is at the bottom (within a few pixels); scrolled up to read
history, they stay where they are. **Every other list of moments reads like a log: newest first**, at the
top: the Timeline, the graph's Recent and a summary's last events, the board's finished tickets, the egress
lines. A rail's day header shows when the day changes from the row above, in whatever order it is read.
(Queues and what waits for the human are not logs: they keep their own order: the order they'll start,
longest waiting first.)

**The thread**, on the left:

- the room's posts (the agent's, the human's, a proposer's are read-only to it);
- the system's messages to the ticket's agents (the task, `not-ready`, `review`, `conflict`, the
  system's `progress`: "in review: pull request #200", "merged"). They're the context, most of all
  in a lead's conversation, where they say what became of the tickets it proposed;
- **event lines**: the timeline's events, as one quiet line each, where they happened in the
  thread (queued, a turn started and how long it took, the pull request opened, a review sent,
  merged, blocked). **The same wording and look as the timeline**, from the same code, so an event
  reads once and is recognised in both places;
- **proposals once**, as a card with what it can do (a proposed review: its verdict, its text
  rendered, Copy and open, and Post once [lead-assists.md](lead-assists.md)'s A3 is built). The
  raw duplicate of the proposal's text goes;
- one box at a time: the answer box while a question is open, the note box otherwise, each
  offering only the types the human may post there.

**The right pane**, when the conversation is a ticket's, in the order of what the human looks for
(a room that belongs to no ticket has none, [rooms.md](rooms.md#open-questions)):

1. **Agents** (the card): running, waiting, parked or blocked, its turns and tokens, with its budget. First,
   so it says at a glance whether the agent is doing anything.
2. **Needs you**, only when something is open, and only this conversation's: one short line for each
   open request (what kind, its first words, when), in time order, in the Graph's Needs you style.
   - A **question**: clicking scrolls the thread to it and focuses its answer box. It has no Dismiss: a
     question clears only when it is answered or the ticket is stopped (a parked agent is waiting for it).
   - A **proposed review** (Post / Edit on its card) and a **proposed ticket** (Queue / Edit / Discard on
     its bubble): clicking scrolls the thread to the message and lights it briefly. Each has **Dismiss**.
   - In the conversation of any role that **delivers pull requests** (by what the role delivers, never its
     name: `worker`, `worker-local`, …), two more lines, while its ticket is in `review`:
     - **"Pull request #N ready for review"**, from the latest accepted `ready-for-review`, with the summary's
       first words. Its action is **Open the pull request** (new tab); with no lead following the ticket and
       one running, it also has **+ lead** (the members line's Follow). No Dismiss: the worker waits on it. It
       clears when a review is posted on the pull request (by anyone: GitHub moves the ticket out of `review`;
       Post through regisseur records `review.posted`), when it is merged, or when a newer `ready-for-review`
       replaces it. The worker's `ready-for-review` bubble also shows Open the pull request.
     - **The lead's proposed review of this pull request**, if a lead proposed one and it still stands: the same
       `ProposedReview` card (Post / Edit / Dismiss, verdict, commit) in the right pane, since the message is in
       the lead's room, not this thread; clicking the line scrolls to it, and the ready-for-review bubble
       has a line with the verdict and a link to it. Post is the same op as in the lead's room and clears both.
     - Data: no new server state or read. The page reads the messages of the running leads' rooms (and of a
       room whose summary `waiting` is a proposed review of this pull request) with the existing room read,
       and the leads' events for dismissals.
   - Acting clears the line and the notice: an answer, Post, Queue, Discard (a proposed ticket is open only
     while its ticket is a draft).
3. **Read the ticket**, a link that opens the ticket full-window as a document, `/i/<inst>/tickets/<id>?read`:
   rendered Markdown, the page of a draft (`TicketPage`), for a ticket in any state, with "← back to the
   conversation". Read-only (no Queue, Edit or Stop). `?read` is the one case where a ticket that started
   isn't redirected to Messages (`redirectOf`). The ticket's text isn't in the pane: it floods it, and the
   `task` message stays in the thread as the record of what the agent was sent.
4. The **timeline** (newest first, in a box of its own with a height cap, like the thread; the quickest way
   to see where a ticket stands).
5. What else the ticket has: the tickets it proposed and follows (a lead), the pull request, Stop.

**Dismiss** is recorded. The web app's `POST /api/tickets/:id/dismiss` `{message}` asks regisseur's
viewer-only op `dismiss` `{ticket, message}`, which records `ask.dismissed` (the ticket, the message's id,
`via: "viewer"`, `by: "human"`). It refuses, with the reason, a question ("answered, not dismissed"), and a
message that isn't an accepted `propose-review` in the ticket's room or `propose-ticket` from the ticket's
record, or that was dismissed already. A dismissed proposal no longer waits, as a posted one (`review.posted`)
doesn't: the room summary drops it, so the badge clears in the Messages list, the Graph and the Dashboard, and
in other tabs (the stream carries the event; `standing` keeps the page right between polls). The message stays
in the thread and reads "dismissed" in place of its buttons.

At 390 wide, the list, then the conversation, one at a time, with the way back; the pane follows
the thread, in the same order.

## The list

Every conversation the human is in: waiting first, saying for what ("question", "review to
post"), then the most recent. A lead's conversation is one of them, started with **New
conversation**. Closed rooms of finished tickets are hidden behind Show closed, as now.

**What waits on the human** is one rule, the same in the list, the Graph and the Dashboard: an
open question until it's answered; a proposed review until the human acts on it (Post, or Dismiss), or its pull
request is merged or closed, or gets a newer commit than the one reviewed.

## Addresses

A ticket's page follows its life. Before it starts (a draft, a queued ticket, one finished without ever having
an agent or a room) it is a document in Tickets, `/i/<inst>/tickets/<id>`: one readable column with its facts,
actions and text; Edit turns it into the form in place (`?edit`). Once it starts it is a conversation in
Messages, `/i/<inst>/messages/<id>`. Each address redirects to the other's when the ticket is of that kind, so
links keep working (`pageFor`, `ticketPath` in web/src/board.ts; `redirectOf` in web/src/route.ts).
`/i/<inst>/tickets` is the board. A side pane only holds facts about the main thing, never the main thing itself.

## The board

- **Drafts**, with who proposed them, and Queue, Edit, Discard.
- **Queued**, in the order they'll start, with "waits for a slot" when slots are full.
- **Running and in review**, one line each, linking to the conversation; leads aren't listed
  here (they're conversations), beyond a count linking to Messages.
- **Finished**, as now.
- **New ticket**, as now.

The "Waiting for you" section moves out: Messages puts what's waiting first.

## Milestones

| | Goal | Done when |
|---|---|---|
| C1 | A proposal stops waiting | The rule above, in the web app's `room_waits` and the page's: a proposed review no longer waits once its ticket's pull request is merged or closed, or has a newer head than the reviewed commit, or the human has posted in the room after it. Tests for each. (Small; queued with this design.) |
| C2 | One conversation view | Messages' conversation is the view above: the thread with the system's messages, event lines (shared with the timeline) and proposals once; the facts panel with the ticket page's content. Screenshots at 1280 and 390 from made-up data, in the PR. |
| C3 | The board | Tickets is the board above; the ticket page's address redirects to the conversation; the board's tickets link to it. |

Then [lead-assists.md](lead-assists.md)'s A3 adds Post to the proposed review's card.

## Built (C1)

- A proposed review (`propose-review`, its `pull_request` naming the PR) in a room waits on the
  human until the first of: the human posts anything in that room after it (answer or note); the
  ticket whose `pull_request` is that PR is no longer in `review` (or isn't listed); a later
  ready-for-review naming that PR is recorded. Questions are unchanged: they wait until answered.
- One place per side: `room_waits` / `review_stands` in crates/webapp/src/api.rs (the summaries of
  `GET /api/rooms` and the metrics use it; the server holds the latest ready-for-review per PR),
  and `standing` / `withRoomWaits` in web/src/rooms.ts, which re-applies the ticket-state part to
  the page's own tickets list. The room's `waiting` carries the proposal's `pull_request`.

## Built (C2)

- Messages' conversation is the view above (`Pane` in web/src/components/Messages.tsx): the thread on the
  left, the ticket's facts on the right (below the thread under 1280 wide, and at 390 the list and the
  conversation are still one at a time). A room with no ticket has no facts.
- The thread (`threadItems` in web/src/thread.ts) is the room's posts, the system's messages to the ticket's
  agents and the ticket's events in time order. The system's `not-ready` and `conflict` events are left out
  of it: the message says it. A reason body (`not-ready`) renders as its sentence.
- One function words an event: `timelineRow` in web/src/model.ts, drawn by `EventRow`
  (components/EventLine.tsx) in the Timeline and in the thread. The words fixed with it: dotted event names
  (`agent.blocked` is "agent blocked"), "created as queued" for a first state, durations without a trailing
  "0s" ("2m").
- A `propose-review` is its card where it was posted (the ticket page's separate card went; the thread has it).
  Headers name the sender in words (`whoWord`) and no room address; chips are words (`typeWord`).
- One box (`boxFor`): the answer box on the oldest open question when the human may answer, else the note
  box when it may post a note.
- The list says for what a conversation waits (`waitFor` in web/src/rooms.ts): "question", "review to post"
  (an agent's wait on a pull request review outside a room: "review").

## Built (C3)

- Tickets is the board (`Tickets` in web/src/components/Tickets.tsx; the grouping is `board` in web/src/board.ts):
  Drafts (who proposed each; Queue, Edit, Discard), Queued (numbered in the regisseur's queue order, a ticket it
  doesn't list last; each says why it waits, as "waiting for a slot"), Running and in review (one line: title,
  state, the agent's state, the pull request; the line opens the conversation), Finished and New ticket as before.
  Leads aren't lines: "N leads running" links to Messages. "Waiting for you" is gone from the page.
- `/i/<inst>/tickets/<id>` redirects (`redirectOf` in web/src/route.ts, replacing the address) to
  `/i/<inst>/messages/<id>`, search kept (`?edit`). Links in the app (the Graph's "Open ticket", the board, a
  draft's "on <lead>", the Dashboard, Lead drafts) point to the conversation. A ticket with no room that isn't a
  lead (a draft, a queued ticket) opens as a conversation too (`ticketConversation`); an id nobody has says
  "No such ticket".
- The ticket page's component (`TicketView`) is gone; `TicketActions` and `TicketAgents` live in
  components/TicketFacts.tsx and the conversation shows them. The conversation's header gains the "waiting for a
  slot" reason the ticket page had.
- The header's members line (`membersLine` in web/src/rooms.ts): each member of the room from `/api/rooms`
  by its role, "you" for the human, "(reads)" for one that can't post: "worker · you · lead (reads)". No room, no line.

## Built (draft-page)

- `TicketPage` (web/src/components/TicketPage.tsx) is the document. regisseur sends a ticket's text for a
  draft only, so a queued or finished document links to the ticket's file in the work repo instead.
- Messages no longer opens a ticket that hasn't started. A task message shows its text in full.
