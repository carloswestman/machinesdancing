# Using the web app

The web app is your view of the system, and the one place you can answer an agent or stop a ticket
without a shell ([web-app.md](../design/web-app.md) is the design). It shows what mime and
regisseur record; it holds nothing of its own, so reloading the page or restarting the app loses
nothing. This guide is for day to day use. Installing it is in
[development.md](development.md#running-the-web-app).

What it does today: four pages, **Graph** (the home page, `/`), **Lead** (`/lead`), **Tickets** (`/tickets`) and **Dashboard** (tabs under the header), with the graph, the tickets list, a ticket's conversation, answering, stopping, and a live
feed. The graph's travelling messages and a page for the egress alone are not built yet.

## Opening it

Open `http://ADDR:8080/` in a browser on the same private network as the host (its tailnet, on
The host). `ADDR` is the address in `listen` in `/etc/webapp/config.toml`, or a name from its
`allowed_hosts`. There is no login: whoever can reach it acts as you, so don't expose that address
anywhere else. From outside the network it doesn't answer at all.

## Several instances

A host can run more than one instance (a team's setup, with its own tickets, agents and
conversation: [instances.md](../design/instances.md#several-instances)), and this is still the one app.
With one instance nothing is different, except that the address says which: the page you opened as
`/tickets` is now `/i/NAME/tickets`, and your old bookmarks work, as they are sent to it.

With two or more, a small list of the instances' names appears at the top, before the slots.

![The header with the instance list, on made-up data](../images/instances.png)

- **Choosing one** shows that instance's page, and the address keeps the choice: send someone
  `/i/NAME/tickets`, or bookmark one instance's Dashboard. Choosing another keeps you on the same page
  (Tickets stays Tickets), but not on what belongs to the one you left: from a ticket's page you go to the other instance's tickets,
  and the agent you had selected in the graph is not selected.
- **Each instance's tickets, conversation, feed, dashboard and egress show only under it**, and what
  you do (an answer, a note, queue, stop) goes only to the instance you are looking at. The
  same ticket id in two instances is two tickets.
- **Two tabs on two instances** each follow their own live feed. The tabs on one instance share one
  connection, as before.
- **Old addresses.** An address without an instance (`/tickets`) goes to the first instance in the
  list. Someone who has `/api/tickets` in a script gets the answer with one instance and an error that names
  `/api/i/NAME/` with several.
- **What you won't see:** the egress of a VM that belongs to no instance, one started by hand without
  regisseur. barre records it, and the app shows it under none of them.

If the page says **403** or "reload the page" after you've left it open a long time, or after the
app restarted, reload it: a write needs a fresh token, and the page fetches one on load.

## The Tickets page (`/tickets`)

The header shows the **slots** (agents running, of the maximum, and how many tickets are queued)
and the state of the connections (see [A tool shown as down](#a-tool-shown-as-down)).

Below it, top to bottom:

- **Waiting for you**: every question an agent has asked you and you haven't answered, then every
  pull request waiting for your review (linked), with how long each has waited. Open the ticket to
  answer. This is the part to check first.
- **Tickets**: every ticket that isn't finished, the ones that need you first. Each card shows:
  - its name and title, and its **state** (`queued`, `in-flight`, `review`, `blocked`, …, as in
    [regisseur.md](regisseur.md#a-ticket)) with the reason, if there is one;
  - a **? question waiting** mark when an agent waits for you;
  - each agent: its role and VM, whether it's *in a turn* (working) or *waiting*, its **turns**
    and **tokens** used against the [budget](regisseur.md#budgets) (the number turns red from 90%
    of it), and why it's blocked, if it is;
  - the pull request, as a link to GitHub. Review and merge there: the web app doesn't.

  Below them, quieter, the last five **finished** tickets (a button shows the rest), each in the same
  three lines: name and state; title; pull request (`#85`, linked), when it finished, and the turns
  and tokens it used. A ticket regisseur can't read shows as
  `✕ invalid ticket`, with why; fix the file as in [regisseur.md](regisseur.md#when-somethings-wrong).
- **New ticket**, and **Drafts** above the tickets: [writing a ticket from the app](#writing-a-ticket-from-the-app).
- **Live**: the feed of what's happening ([what the kinds mean](#the-feed)). On a wide screen it
  is the right column, as tall as the window, and stays in view as you scroll; on a phone it comes
  after the tickets that aren't finished and before the finished ones.

Every time on the page is **UTC**, like the dashboard's days.

## The Lead tab (`/lead`)

> This tab is now **Messages** (`/messages`), the console for every conversation you are in: [rooms.md](../design/rooms.md#built-r3-part-2). `/lead` redirects to it, **New conversation** starts a lead as the box below did, and the tickets a lead proposed are on its ticket page. The rest of this section describes the lead's conversation, which is unchanged.

A lead is an agent you talk with, which reads the code and the tickets, asks what it needs to, and
proposes tickets as drafts ([lead.md](../design/lead.md)). It never queues a ticket: you do. Underneath
it is a ticket like any other, so it holds a slot while it runs, and only one runs at a time.

**Starting one.** With no lead running the tab is one box, **What do you want to work on?**, and
**Start** (Ctrl or ⌘ + Enter does the same). Start writes and queues a ticket for the lead's role
(the one that delivers messages), with an id like `lead-1203-2031` (UTC month, day, hour, minute),
the first line of what you wrote as its title and all of it as its task. The tab says **Starting
the lead…** while the ticket is queued and its VM boots; if the lead's role can't start (another
lead's ticket is running, or no slot is free), the ticket waits like any other and the Tickets page
says why.

**Talking.** Once it runs, its **Conversation** fills the page, the same as on a ticket: its
questions have an answer box in place, and a box at the bottom sends a **note**. A note costs a turn
of its budget, which is why the page says so. Under the title, one quiet line says what it is doing:
*thinking* (in a turn), *waiting for you* (a question is open), or *idle: waiting for a note*, and its
turns and tokens against its budget. Beside the conversation (under it on a phone) are **the tickets
it proposed**, in any state, drafts first: a title, a state and a link to the ticket's page, where a
draft is read, **Queued**, **Edited** or **Discarded**. Its messages to `system` show as `system`, with a hover that says it is regisseur, the
control plane.

**Closing.** **Close the lead** asks first: the lead ends and its VM is removed, and its conversation
stays in the record. Confirming with **Close it** stops its ticket (`cancelled`, as in [Stopping a
ticket](#stopping-a-ticket)); the drafts it proposed stay as they are. A closed lead is under
**Finished** on the Tickets page with a `lead` mark, and opens on the ticket's page with its whole
conversation. A lead whose budget is spent is `blocked`, as any ticket is, and the tab says why.

On the **Graph** a lead is an agent with a second outline inside its box and the word `lead`; the
colours still mean what they always mean. The hub on the right is **regisseur (control plane)**: it
speaks as `system` on the bus, so that is the name in the Conversation and in the records.

## Writing a ticket from the app

**New ticket**, on the Tickets page, opens a form:

1. Write the **title**. The **id** (the file's name, `tickets/<id>.md`, and the branch `ticket/<id>`) is
   suggested from it, lowercase with dashes; change it if you like. An id is used once: not again,
   even after the ticket is gone.
2. Write the **text** in Markdown, in one editor with two tabs: **Write**, a full-width box that
   grows with its text, and **Preview**, the same rendering a draft's ticket view shows. Switching
   tabs keeps the text. Ctrl or ⌘ + Enter saves it as a draft.
3. **Repo** and **role** are asked only when the instance has more than one. Left as "any", regisseur
   picks the only one that fits.
4. **Save as draft** writes it as a `draft`: nothing runs. **Queue** first shows the file exactly as
   it will be written, front matter included; **Queue it** writes it as `queued` and it starts when a
   slot is free.

Each field is checked before anything is sent, with the same rules regisseur uses
(`crates/regisseur/types/ticket.json`); a problem is shown under its field. If regisseur still refuses
(an id already used, a role the instance doesn't have), its reason is shown and nothing was written.

**Drafts** are listed above the queue, whether you wrote them here or by hand in the work repo.
A draft's card is short: its id (a link to the ticket view), title, "proposed by", and the first two
lines of its text, muted. Each has **Queue**, **Edit** (opens the ticket view in edit mode, the form
filled in, the id fixed) and **Discard** (after a confirmation: the file is deleted and the id isn't
used again). The change shows up on its own, without a reload. A draft's **ticket view**
(`/tickets/<id>`) reads as a document: under the header, its text rendered in one readable column,
then the same three in place of **Stop**, since nothing runs in a draft to stop. No editor is shown
until Edit; Discard, once done, goes back to the Tickets page. Queued and running tickets keep **Stop**; `regisseur stop` refuses a draft too
("<id> is a draft: discard it, or queue it"). Each is one commit to the work repo by regisseur's GitHub App, saying it was written,
edited, queued or discarded from the web app.

A draft an agent proposed says so: "proposed by worker:cfb213e9", with a link to the ticket that
VM was on when regisseur can find it, on the draft in the list and on its ticket view. Edit it as
any draft; the form doesn't show who proposed it, and your edit keeps it, as does Queue. A VM may
have three open drafts at a time (the instance's `drafts`); queue or discard some and it can propose
more. See [lead.md](../design/lead.md#built-l3-part-1-an-agent-proposes-a-ticket).

This needs the `write`, `queue` and `discard` operations of regisseur's viewer socket
(`regisseur` installed with L1), and the web app to be the version that follows it.

## Reading the graph

The home page, `/`, is the live graph. From the top:

- **Needs you**: one line above the graph with the counts, `? 2 questions · ■ 1 blocked · ✕ 3 refusals` (or "Nothing needs you"). It is always one line and doesn't move. A count is a button: it opens the list at that kind. The list (the first 12, then "Show the other N") is in the **side panel** while nothing is selected (on a phone, in a box under the line that scrolls): what wants you, strongest first. `? question waiting, 12m` (the agent has waited
  12 minutes; it stays until you answer), then `■ blocked` tickets, then `✕ refused` (a message mime
  didn't accept, a connection barre refused, a check that failed). Each is a button that opens it, and the graph moves to it. A selection shows its detail in the panel, with **← Needs you** to go back (Escape does the same).
- **The graph**: you, `system`, barre (the egress) and an agent for each ticket running. An agent's
  shape and light say what it's doing: a hexagon with the strongest light is a question waiting; a
  chamfered block is blocked; a pill is in a turn; a plain box is waiting; a dashed box is gone. Every
  one also says it in words. A line is a channel (a dashed one is egress); the number on it is the
  messages of the last 10 minutes, and a red `✕` marks where something was refused (for 15 minutes).
  Agents appear when they start and go when they're removed, and stay where they are. An agent
  the page hasn't been told about (its ticket isn't known yet) is drawn with `ticket unknown`
  until a line names the ticket.
- **What moves**: only what means something. A **message** is a dot that travels along its line from
  its sender to its recipient, for about a second; the number on the line goes up and the line is
  heavier and glows for a moment while there is traffic. A **refused** message (a red dot) stops
  part way along its line and stays there as a red `✕`, as does barre's refusal on the dashed
  egress line; a failed check is the `✕` on the agent. An agent that changes state (a turn,
  waiting, a question, blocked) changes shape and light over a third of a second; a new agent gets a
  ring and a removed one fades. A message leaves a short fading trail (a refused one's stops where
  it stopped), and what needs you pulses slowly (a question most, then a block, then a refusal).
  Nothing else moves. With your system's "reduce motion" on nothing
  travels, pulses, glows or fades: the number goes up, a refusal is its `✕`, the camera jumps, and everything changes at
  once; the glow and shadow under the agents stay. If the page can't keep up it draws **flat** and says so above the drawing (no glow, no
  dots, only the numbers), and goes back to moving when there is room. The feed and the list say the
  same as the drawing, in text.
- **Moving around the graph.** The drawing is a window of a fixed size; a camera moves inside it, so
  nothing else on the page moves when agents come and go. **Drag** to pan. **Zoom** with a pinch, or
  Ctrl (⌘ on a Mac) and the wheel, at the pointer; a plain wheel scrolls the page, as it always did.
  The zoom is shown (`100%`) at the frame's top right, with **−**, **+**, **Fit** and **Follow**.
  **Fit** shows everything, in a grid whose columns follow how many agents there are and the shape of the frame (not smaller than 50 %: when there are more agents than fit, it shows the
  top of them, where the ones that need you are, and a marker on the frame's edge says `+12 below`;
  click it to go there). **Follow** eases the camera toward where messages are landing, so a replay can be watched
  without touching it; it is on in a replay and off live, and a pan or zoom of yours turns it off
  (**Fit** turns it back to the page's default). Selecting something out of view brings it into view.
  With the drawing focused: arrows move between nodes (Shift and the arrows pan), `+` and `-` zoom, `0`
  fits. How much an agent shows follows the zoom: zoomed far out it is a dot (with `?`, `■` or `✕`
  beside it if it needs you), then its name, then the whole node from about 95 %. The camera stays
  where you put it while the page is open. On a phone, one finger on the drawing pans it and two zoom.
- **The graph as a list**: the same, as text, for the keyboard and a screen reader. Each agent is a
  button, and so is each of its channels. On the drawing itself, Tab to it, the arrow keys move
  between nodes and Enter opens one.
- **The panel** beside it shows what you picked: a ticket (with its conversation, where you can
  answer, and its timeline), the messages on one channel, or an agent's egress. It doesn't leave the
  page; "Open the whole ticket" goes to the ticket page.

On a phone the list of what needs you is under the counts, then the drawing (behind "Show the drawing of the graph", with the time bar under it), what you picked, the list of agents and the feed.
When you go back in time (below) the graph, the list and the panel all show that moment, and
nothing from the instance as it is now. An agent whose ticket isn't known yet is named by its VM
id, with "ticket unknown" under it.

## Reading the dashboard

The **Dashboard** tab (`/dashboard`) has two parts: it is a page of its own so it isn't buried under the finished tickets.

**Now** is regisseur's live state: how many agents there are and how many are in a turn, the slots
used, the **queue**, the tickets **in review**, and the **blocked** tickets with the reason each
gives. Blocked is violet, with a ■ and the word, and glows; fix it as in
[regisseur.md](regisseur.md#when-somethings-wrong).

**Over time** has a range, **7 days** by default (**Today** and **30 days** beside it). A range is
whole UTC days, today included, so "Today" is the day so far. Every chart has its numbers under
**Show as a table**, and none of them moves, whatever your system's motion setting says.

| Chart | Reads as | Check it against |
|---|---|---|
| **Throughput** | Tickets done per day, counted at a ticket's last `done` | `regisseur ls` shows finished tickets with when they finished |
| **Cycle time per ticket** | One bar per ticket finished in the range, from the ticket first being seen to done: *agent time* (cyan, the turns), *waiting for the human* (amber, a question to its answer, and time in review), and *queue and the rest* (grey: waiting for a slot, blocked, idle). The note above it gives the three as shares of all the time. The axis stops short of a ticket much longer than the rest (marked ▸, the full time in the tooltip and the table) so the others can be read | The questions and answers in `mime log`; the turns' seconds in the `turn.ended` lines of `/var/lib/regisseur/NAME/events/DATE.jsonl` |
| **Tokens per day**, **Turns per day** | What the agents spent each day. Tokens are input, output and cache written, which add up to the **Tokens** figure above; cache reads are far larger, are not in that figure, and show apart under a checkbox, off by default. The dashed line is the limit of the agents that worked that day, added up | The `turn.ended` lines of `/var/lib/regisseur/NAME/events/DATE.jsonl` (`tokens`, `tokens_in`, …); the limits in the ticket's role in the instance |
| **Tokens / Turns per ticket** | The share of its budget a ticket used, over its life in the record; the dashed line is 100%, and the axis always reaches it, so a small share looks small | `regisseur ls` shows each agent's turns and tokens against the budget |
| **Why tickets blocked** | Blocks by kind: `budget-turns`, `budget-tokens`, `turn-timeout`, `turn-failed`, `no-progress`, `vm-gone`, `spawn-failed`, other | The `blocked` tickets' reasons in `regisseur ls`; the `ticket.state` lines with `"to": "blocked"` in `/var/lib/regisseur/NAME/events/DATE.jsonl` |
| **Failed ready-for-review** | **check**: regisseur looked at the pull request and it wasn't ready (no pull request, tests not passing, …). **nudge**: the agent ended a turn with neither a question nor a ready-for-review, and regisseur told it so | The `not-ready` messages from `system` in mime's log |
| **Messages mime refused** | Messages the bus didn't accept, by day, with the most common reasons | `mime log`: the lines with `outcome: refused` |
| **Connections barre refused** | barre's record: the lines with `decision: refuse`, for the whole range, from the day barre began keeping it (`/var/lib/barre/record`). A lookup asked for both `A` and `AAAA` is two lines in the day's count and one row in the list | `barre log --refused` on the host |

**What these numbers can't say** lists, for the range you're looking at, what the record can't
give. regisseur's record from before the dashboard's events (#84) has no first sighting of a ticket
(so a cycle time starts when it went in-flight, without the queue), no budget (the limit is
"unknown", not zero), no kind on a block (shown as "no kind recorded"), no split of the tokens,
and no event for a nudge. A turn cut short by a restart counts as no time, and a failed turn
reports no tokens, so spend is under-counted. The page says so instead of guessing, and a number it
can't compute is written **unknown**, never drawn as zero.

If a tool is down, the numbers that come from it say so: a section that never got its numbers is
replaced by a note naming the tool and the error, and the rest of the dashboard works. A tool that
goes down after it was read keeps its last numbers, with a note. The web app builds the numbers
from the last 30 days of the records when it starts (a few seconds on a busy record) and keeps
them current from the tools' streams, so a restart of the app rebuilds them.

## A ticket's conversation

Click a ticket's name. The page shows:

- **The conversation**, as a chat: the `task` regisseur sent, the agent's progress and questions,
  your answers on the right, and reviews, conflicts and `not-ready` checks, each with who sent it
  to whom, its type, its time and its refs (links open on GitHub). It comes from mime's record, so
  it includes what mime *refused* (marked `✕ refused`, with why). Text is always shown as text.
- **Timeline**, beside the conversation on a wide screen and under it on a narrow one: the ticket's
  events from regisseur's record, oldest first, with times in UTC (and the date when the day
  changes). Each state change says who made it and why (and, for `blocked`, its kind); each turn its
  duration and tokens (the split, when the event has it); an agent starting, with its budget;
  failed checks and `not-ready` nudges, conflicts, reviews and branch updates; and the pull request
  is linked on top. A block is marked `■ blocked`, a failed check or conflict `› told`, an error
  `! error`. It updates as events arrive. Events from before regisseur's #84 lack some fields
  (who and why, the token split, the budget); the timeline leaves those out. Only the newest 2000
  events of a ticket are kept, and the page says so if some were dropped.
- **The lead's review**, on a ticket in `review` when a lead proposed one (the latest, if there are
  several): a chip for its verdict (`approve`, `changes requested`, `comment`), the review as
  Markdown, when it was sent and the commit it says it reviewed (only if its text names one), and
  **Copy and open the pull request**: it copies the text and opens the pull request in a new tab,
  so you paste it into GitHub's review as is or edited. It is a proposal; nothing was posted. Its
  evidence is text (what the lead ran, what it saw at 1280 and 390 wide, what it couldn't check):
  the screenshots stay in the lead's VM. The review is also a line in the Conversation, and the Lead
  tab shows it under the ticket it concerns. If the copy is refused by the browser the button says so.
- **Agents**: each agent's turns, tokens and budget, as on the list.
- **Events**: the feed for this ticket only, since you opened the page.
- The ticket's state, reason and pull request on top.

A very long record is searched only in its oldest part; the page says so when that happens.

## Saying something to an agent

Under a ticket's Conversation (on the ticket page and in the graph's side panel) there is a box,
**Ask or tell the agent**, for a ticket that has an agent and isn't finished. Type a note and press
**Send** (or Ctrl/Cmd+Enter). It goes to the agent as `human`, through mime, and shows in the chat
as your **note**. The agent reads it when its current turn ends, and answers with a **reply**,
which links back ("↩ to your note"); it then carries on. Nothing interrupts a turn: to change
course at once, stop the ticket.

A note costs a turn of the ticket's budget; if the agent is waiting for review, the note wakes it
for a turn. If the budget is spent, or the instance has no channel for notes, the box says who
refused and why, and your text stays. A ticket with two agents lets you pick which one the note
goes to. Notes are limited to 16 KiB.

## Answering a question

An agent's `question` to you is marked **? waiting for an answer**, glows amber, and has an answer
box under it. Type the answer and press **Answer** (or Ctrl/Cmd+Enter). It's sent to that agent as
`human`, through mime, with the question's id as its ref, and appears in the chat at once. The mark
goes away: the question is answered.

If it fails, the box says who refused and why (mime's own words, say that the answer was refused,
or that the question is no longer open) and that nothing was sent. Your text stays in the box.

You can also answer from the shell with `mime send` ([regisseur.md](regisseur.md#while-it-works));
the web app marks its own answers `via: viewer` in mime's record.

## Stopping a ticket

On a ticket that isn't finished, **Stop this ticket** asks first. Confirming with **Stop it**
makes the ticket `cancelled` and removes its VM; an agent in the middle of a turn loses that turn,
and it can't be undone from the page (it's the same as `regisseur stop`, see
[regisseur.md](regisseur.md#stopping-one)); to start it again, set `state: queued` in the ticket. **Keep it running** backs out. A finished ticket has no button.
If regisseur refuses, the page shows its words and the ticket is unchanged.

Besides that, it writes tickets (above). It doesn't merge or approve; those are on GitHub.

## The feed

Each line in **Live** has a mark, a word and the source (`mime` or `regisseur`) with the time. The
colour is never the only signal. In order of weight (from [web/STYLE.md](../../web/STYLE.md)):

| Mark | Word | Means | What to do |
|---|---|---|---|
| `?` amber | question waiting | An agent asked you something | Answer it |
| `?` amber | review | A pull request waits for your review (an agent in `review` waits for exactly that) | Review it on GitHub; a lead's proposal, if any, is linked |
| `■` violet | blocked | A ticket or agent is blocked (budget, failed turns, a VM that's gone, …) | Read the reason; fix it as in [regisseur.md](regisseur.md#when-somethings-wrong), then set `state: queued` in the ticket (the web app can't) |
| `✕` red | refused | mime didn't accept a message (with why) | Usually nothing: it's the bus doing its job. A burst of them is worth a look |
| `●` cyan | active | An agent is working | Nothing |
| `✓` green | ok | Allowed, or a tool that's up | Nothing |
| `!` grey | error | A fault on the way that regisseur usually retries, such as a GitHub 502 | Nothing, unless it repeats |
| `›` grey | told | The system told an agent something: a `not-ready` or a `conflict` | Nothing; the agent acts on it |
| `·` | (none) | Anything else: states, turns, plain messages | |

The feed starts with the last hour on load and then follows live. Only the first two kinds glow.

## Going back in time

The page is live, and the **Time** bar attached to the bottom of the graph (like a video player's controls; under the drawing on a phone) goes back to any
moment and lets you watch it again, like a live video with a rewind. It covers the last 24 hours;
the **Day** field picks an earlier UTC day (as far back as the records hold: a day with nothing
recorded says so), and "Last 24 hours" comes back.

- Its right end is **Live**, which is where the page starts, always at 1×, with no speed control.
- **Click or drag** anywhere to its left to go to that moment; it plays from there. While you drag,
  the playhead moves, and the graph changes to that moment when you pause or let go; nothing
  travels on it meanwhile.
- Not live, there are **Play** and **Pause**, a speed (**1×, 10×, 60×, 600×**) and **Go live**.
  When playing catches up with now, the page goes live by itself.
- The bar and a note under the header give the moment you're watching, in UTC, and say it isn't
  live. Playback runs in proportion to time, at the chosen speed: at 1× a quiet ten minutes takes
  ten minutes, and nothing is skipped (use a faster speed, the trend on the bar or a drag to get
  to where something happened). The playhead glides, also with reduced motion.
- **Marks**: a `?` for a question for you, a `■` for a block and a `✕` for a refusal, in their
  colours (several close together are one, with a count). The hours are labelled along the bar. Click one to go to 10 seconds before it. "Marks on the bar" under it lists them as
  buttons, for the keyboard.
- **The trend**: the faint grey area behind the marks shows where the day was busy: how many agents
  were on the graph at each moment, highest where there were most. It is scaled to the stretch the bar
  shows (the last 24 hours, or the day picked), so two days aren't compared by it; "Up to N agents at
  once" under the bar says the highest count. No agents, no curve.
- **Keyboard**: Tab to the bar; the arrows step a minute (Shift: ten), Page Up and Down an hour,
  Home goes to the start, End goes live.

The graph, its list, its panel and the Live feed show the moment you're watching, and nothing
from the instance as it is now. An agent the record never started (known only from messages) leaves the graph after 30 minutes with no line naming it, and returns if one does. The Tickets page, Now, Finished and the dashboard stay live, and
the live stream is closed while you're in the past (the Tickets page's feed says so); **Go live**
reopens it. The page asks `GET /api/history` for a day once and keeps it while the page is open
(at most three days), so going back and forth within them is quick. A day with more than 50 000
lines is shown up to that many and the bar says so; barre's note says how far back its refusals go.
With `prefers-reduced-motion` the bar works the same, and the graph's messages don't travel.

For links, tests and measuring there are still addresses that start a page in a replay (the bar
isn't shown there, and the live stream isn't opened):

| Address | Plays |
|---|---|
| `/?replay=generated` | A made-up busy day: 70 tickets, up to 35 agents at once, with questions, reviews, conflicts, blocks and refusals. The same each time. Nothing in it is from your instance |
| `/?replay=2026-11-27` | That UTC day of regisseur's events and mime's record, as `GET /api/history?day=2026-11-27` gives them, with barre's refusals of that day, from its record |
| add `&tickets=140` | For the generated day: that many tickets (up to 1000), to try the page at a scale |
| add `&from=13` | Start at that UTC hour: what came before is applied at once, then the rest is played |
| add `&speed=600` | Faster: the lines keep their spacing, divided by the speed (1 by default, up to 100000) |

A bad day or speed, or a tool that doesn't answer for the day, is said in the note and nothing plays.

To write the generated day to a file, for a test or a measurement: from `web/`,
`node scripts/write-day.ts --seed 1 --tickets 70 day.jsonl` (a `{source, id, event}` per line).
How the page and its bar are measured is in [web/spike/](../../web/spike/measure.mjs).

## A tool shown as down

The header shows `regisseur up` or `mime up` in green, and **`regisseur down`** or **`mime down`**
in red when the web app can't reach that tool (hover for the error). Also `live` in cyan when the
event stream works, or `stream lost: …` / `connecting…` in violet when it doesn't.

- **A tool down**: the web app is fine, the tool isn't, or its viewer socket is missing. The page
  keeps showing what it last saw, with "Showing what was last seen", and retries. On the host:

  ```bash
  systemctl status regisseur mime@NAME          # running?
  journalctl -u regisseur -u mime@NAME -o cat -n 50
  ls -l /run/regisseur/NAME/viewer.sock /run/mime/NAME/viewer.sock
  ```

  Restart the tool if it's stopped. If it runs but its viewer socket is missing, it was started
  without `--viewer-group webapp`: reinstall it with its `scripts/install-*` script
  ([development.md](development.md#the-viewer-sockets)).
- **The stream lost**: the web app itself, or the network to it, is the problem. Reload the page;
  if it stays lost, `systemctl status webapp` and `journalctl -u webapp -o cat -n 50`.
- **Writes fail while reads work**: reload for a fresh token. If mime or regisseur is down, an
  answer or a stop is refused with its error, and nothing is sent.
- **Nothing loads at all**: the address isn't reachable from your machine (are you on the
  tailnet?) or `webapp` isn't running.

While a tool is down an agent is not harmed: tickets and the bus keep running without the page.
