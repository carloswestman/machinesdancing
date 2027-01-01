# Scheduled tickets — design

Some work recurs: a daily check of a pipeline's output quality that fixes what it finds, a weekly
dependency update, a nightly run of a slow test suite. Today a human writes that ticket again every
time. A **schedule** writes it instead: a ticket template in the instance, on a timer. Everything after
the ticket is written is what already exists: the queue, a role, its budget, the room, review and
merge. This is the foundation for recurring work, and it adds no new kind of agent.

## The need

The first use is a daily quality check of a data pipeline's output: a worker measures the output
against the repo's own samples, fixes the worst case it finds, and opens a pull request, or says
there was nothing to fix. The instance's specifics (which check, which data, which tools) live in
that instance's template, not here.

## In the instance

*As built in S1. S3 moved schedules to the work repo, beside the tickets ([below](#schedules-you-read-and-edit-s3)): the fields stayed, and `instance.toml` no longer reads them. This section is how S1 first had them.*

A schedule is configuration, reviewed like the rest of the instance. In `instance.toml`:

```toml
[[schedules]]
name = "quality-check"                 # unique in the instance; the ids' prefix
template = "schedules/quality-check.md"
cron = "0 7 * * 1-5"                   # five fields: minute hour day month weekday
tz = "UTC"                             # an IANA zone; default UTC
state = "queued"                       # or "draft": the human queues each run
followed_by = "lead"                   # optional: the running lead of this role follows each run
```

The **template** is a ticket file in the instance repo: front matter (`title`, `repo`, `role`) and
the text. `{date}` in the title or the text becomes the run's date (`2027-01-04`). Not the work repo:
what runs by itself on a timer is the instance's configuration, changed only by a reviewed pull
request.

`regisseur check` refuses: an unknown or malformed `cron`, an unknown `tz`, a missing or unparseable
template, a role or repo the instance doesn't have, a `name` that isn't id-safe or is used twice,
`state` other than `queued` or `draft`, and a `followed_by` that isn't a role of the instance
that delivers messages (a lead's).

## In regisseur

Each pass, for each schedule, regisseur works out the latest scheduled time that is due (at or
before now, in the schedule's zone) and hasn't run yet.

- **A run is a ticket.** It writes `tickets/<name>-<yyyymmdd>-<hhmm>.md` to the work repo through
  the same path as every ticket (`author.rs`, committed by its App), with the template's front
  matter and text, the schedule's `state`, and `origin: schedule:<name>`. The id comes from the
  scheduled time, so a second pass, a restart or a second regisseur reading the same config makes
  nothing new: the id is taken.
- **One at a time.** A run is skipped while any earlier ticket of the same schedule is open (not
  `done` or `cancelled`): yesterday's pull request still in review means no second one today.
  `schedule.skipped` is recorded, with the open ticket.
- **Missed runs.** After downtime, only the latest missed time runs; older ones are dropped, and
  recorded as skipped. A daily check that was down for three days runs once, not three times.
- **What ran.** regisseur keeps each schedule's last run time in its state, and records
  `schedule.ran` (schedule, scheduled time, ticket). The state, not the work repo, says what ran:
  a draft the human discarded isn't made again.
- **The clock** is regisseur's clock (`clock.rs`), so the tests drive time.
- **Slots and budgets** are as for any ticket: a queued run waits its turn, and its role's budget and
  parking apply.

### Nothing to fix

A worker ends a ticket with a pull request, or waits on a question. A daily check often finds
nothing, and today it could only ask a question and wait. So a worker on a **scheduled** ticket may
send `nothing-to-do` to `system` (`text`, `refs`: what it checked and why nothing needs changing).
regisseur marks the ticket `done` with that reason and removes the VM, as on a merge. It's a new type
because regisseur reads it (the message-types principle). On a ticket not made by a schedule it is
refused, so a worker can't close ordinary work by saying there's nothing to do. The role's
instructions for scheduled work say when to use it.

### Who watches a run

A run is watched the way any ticket is, by a **follower** ([rooms.md](rooms.md#followers)), with no
new mechanism. With `followed_by = "lead"`, when a run starts regisseur attaches that role's
running lead as its follower, as the human's **Follow with** would. An instance runs at most one lead
per role at a time ([lead.md](lead.md)), so this names one agent, or none. From
there it's the follower's usual part: it reads the room, wakes on the worker's questions, gets the
"in review" and "done" notices (`notify-proposer`), and proposes its review in its own room, where
the human posts or edits it.

- **No lead running:** the run goes ahead unfollowed, like any ticket; the human can attach one by
  hand.
- **Nothing to fix:** the follower's "done" notice carries the `nothing-to-do` reason, so it knows
  the check came back clean.
- **Where it shows:** in the lead's conversation under "Tickets it follows", with its other work;
  on the board, as any ticket. No screen of its own.

Leads live until the human closes them, so a run is followed only while one is running. Starting a
lead for a run when none is running waits for the need (open question 3). Notices when a run is
skipped or fails wait for the need too.

## In the web app

- **The Instance tab** lists each schedule: name, when (the cron in words where it's simple, else
  as written, with the zone), the next run, the last run and its ticket, and the runs skipped.
- **A ticket made by a schedule** says so where a proposed ticket says who proposed it: "made by
  schedule quality-check", linking to the Instance tab.
- A `nothing-to-do` reads in the conversation like the other system messages, and the finished
  ticket shows its reason on the board.

## Schedules you read and edit (S3)

S1 put schedules in `instance.toml`: configuration, changed only by a reviewed pull request, and
shown read-only on the Instance tab. In use, a schedule is a ticket on repeat, and the human should
read, change, pause and add one where tickets are, as easily as a ticket. So S3 moves them.

### Where they live: the work repo, beside the tickets

A schedule is a file, `schedules/<name>.md` in the work repo: the ticket template as the body, and
its timing in the front matter.

```markdown
---
title: "Quality check {date}"
role: worker
repo: owner/repo
cron: "0 7 * * 1-5"
tz: UTC
state: queued
followed_by: lead
paused: false
---
What to check, what counts as a failure, what to fix, and when there's nothing to do.
```

- **Written as tickets are.** The web app writes it through regisseur's viewer socket
  (`write-schedule`, `pause-schedule`, `resume-schedule`, `delete-schedule`, all viewer-only), and
  regisseur commits it with its App. An edit on GitHub works too, as for tickets. An agent can't
  write a schedule; a lead proposing one waits for a need.
- **Checked on write** with the same rules `regisseur check` applies today: cron, zone, state,
  `followed_by`, the template's fields. A file that doesn't parse (edited by hand) is shown with its
  error and makes no runs, as a broken ticket is.
- **`instance.toml`'s `[[schedules]]` goes.** No instance uses it yet; `regisseur check` warns if one
  is there, pointing to the work repo.

Why this is safe to change live: a schedule makes tickets, and the human already writes tickets live
that start agents. A schedule does nothing a ticket doesn't; only the human's viewer socket changes
one, and every change is a commit in the work repo's history.

### What an edit means

- **A new schedule, or one resumed, starts from now:** no past time runs, as in S1.
- **A changed cron or zone** also starts from now, so an edit never triggers an immediate run for a
  time that passed under the new timing.
- **A changed template** takes effect at the next run; runs already made keep their text.
- **Paused** makes no runs and records no skips. **Deleted** stops it; the tickets it made stay.
- A schedule's id is its name: renaming is deleting one and adding another.

### In the web app: a section of Tickets

- **The board** gets a **Recurring** section: one row per schedule with its name, when in words
  ("weekdays at 07:00 UTC"), the next run, and a chip for paused; and **New schedule** beside
  **New ticket**. The Instance tab's read-only cards go: one place for schedules.
- **A schedule's page** (`/tickets/schedules/<name>`) is a document, as a draft ticket's is: the
  title, a line of facts (when, zone, state runs are made in, followed by, next run, paused), the
  actions (**Edit**, **Pause** or **Resume**, **Delete**), the template rendered, and **its runs**,
  newest first: each run's ticket with its state and, for a finished one, its reason ("nothing to
  do: …", merged, cancelled).
- **Edit** turns the page into the ticket form, with the schedule's fields added: cron (with the
  "when" in words beside it as it's typed), zone, state, followed by. **New schedule** opens the same
  form empty.
- A run's ticket keeps "made by schedule <name>", now linking to the schedule's page.

## What it isn't

- **Not a workflow engine.** No steps, branches or dependencies between runs; a run is one ticket.
  Dependencies between tickets (`after`) stay a separate idea, waiting for its need.
- **Not autonomy.** A run does what any ticket does: a worker opens a pull request and the human
  merges. What a schedule saves is writing the ticket.
- **Not production access.** A run reads and changes what its role may, as any ticket. A check
  that needs a running system's data needs a role with that access, designed separately.

## Milestones

| | Goal | Done when |
|---|---|---|
| S1 | Schedules in regisseur (**built**, see below) | `[[schedules]]` loaded and checked; a run followed by the running lead of `followed_by`'s role, and unfollowed when none runs; a run written at its time with its id, `origin` and `state`; a second pass makes nothing; a run skipped while one is open; after downtime only the latest missed run; `schedule.ran` and `schedule.skipped` recorded; `nothing-to-do` ends a scheduled ticket and is refused on another. All driven by the test clock. |
| S2 | The web app (**built**, see below) | The Instance tab lists the schedules with next and last runs; a scheduled ticket says which schedule made it; `nothing-to-do` in the conversation. |
| S3 | Schedules you read and edit (**built**, see below) | Schedules in the work repo, written and checked through the viewer ops; the Recurring section and the schedule's page, with Edit, Pause, Resume, Delete and New schedule; an edit starts from now; `[[schedules]]` in `instance.toml` warned about. |
| S4 | First real schedule | One instance runs a daily schedule for a week: runs made on time, none doubled, one skipped while its pull request was in review, and at least one `nothing-to-do`. |

### What S1 built, and what differed

S1 is in `crates/regisseur` (`schedule.rs`, and `schedules_pass` in `serve.rs`). The design held, with these differences and choices:

- **Libraries.** `croner` parses and walks the cron (its parser is set to five fields, no seconds,
  year or `@nicknames`), and `chrono-tz` has the zones. Both are small, widely used and maintained;
  `croner` finds the previous time as well as the next, which "latest due" needs, and handles
  daylight saving changes; `chrono-tz` ships the IANA database in the binary, so no host `tzdata` is read.
  Nothing is parsed by hand.
- **A schedule seen for the first time starts from now.** The design says the latest due time "that
  hasn't run yet"; with nothing kept, that would run a daily 07:00 schedule added at 15:00
  at once. regisseur instead keeps the latest time at or before now as dealt with, and the first run
  is the next scheduled time. If its kept state is lost, it skips to the latest time rather than
  running it again; the id would be taken if it had run.
- **What's kept.** `schedules.json` in regisseur's state: per schedule, the latest time dealt with
  (run or skipped) and the latest that ran, with its ticket. A skipped time is not retried later,
  so `schedule.skipped` is said once.
- **Skipped events.** A time skipped for an open ticket, or older missed times, each record
  `schedule.skipped` with `schedule`, `time` and `why` (and `ticket`, the open one). After a long
  downtime only the newest 20 missed times are listed one by one, and one more event says how many
  weren't (at most 1000 are counted). An id that's taken already is skipped too, with that as the reason.
- **Open** means a ticket with `origin: schedule:<name>` in any state but `done` or `cancelled`, a
  draft too. A discarded draft's file is gone, so it is not open.
- **`origin`.** `schedule:<name>` matches the ticket schema's pattern. Everything that reads `origin`
  as `<role>:<vm>` goes through `ticket::proposer`, which has no one for a schedule: `notify-proposer`
  tells the followers only, the room has no `proposer` member, the listing has no `origin_ticket`,
  and drafts are counted per exact origin, so a schedule's drafts count for no agent. A role may not
  be named `schedule`. The web app shows the origin as written ("proposed by schedule:qc"); its own
  wording is S2's.
- **`nothing-to-do`** is refused, with a `not-ready` to the worker saying why (the channel the worker
  already has), on a ticket no schedule made, and also on one with a pull request or not in flight.
  The done notice to followers ends with the reason ("nothing to do: ...").
- **`followed_by`** attaches the lead once the run's agent is in flight, in a commit of its own
  ("followed by LEAD, by schedule:NAME"). A lead that starts later doesn't follow runs already going.
- **The `instance` op** answers with `schedules`: each with `next` and, from what's kept, `last`
  and `last_ticket`. `regisseur check` prints each with its next run.

### What S2 built, and what differed

S2 is in `web/` (`InstanceConfig.tsx`, `instanceView.ts`, `Tickets.tsx`, `TicketPage.tsx`, `Messages.tsx`, `model.ts`). The webapp crate needed no change: it passes the `instance` op through, `schedules` included.

- **Schedules section** on the Instance tab, only when there are any: a card per schedule, in the roles' look (when, state, followed by, next run, last run with its ticket). The cron is in words for a daily time, weekdays, weekends, one weekday or one day of the month; anything else is shown as written with the zone.
- **"made by schedule <name>"** replaces the raw origin on drafts, in the board's running rows, on the ticket page and in the conversation's facts line (the conversation had no "proposed by" before). It links to `/instance#schedule-<name>`, which scrolls to the card.
- **`nothing-to-do`** is the worker's message to system, shown as a message with its text as headline (from the type's schema). The thread leaves out the event of the same name, as it does for `not-ready`; the timeline has it ("nothing to do: <text>"). The Finished list shows the ticket's reason when it starts with "nothing to do".
- **`schedule.ran`** is worded in the ticket's timeline, if its events include it.
- **`schedule.skipped` is not shown.** The Instance tab doesn't read regisseur's events (only barre's egress counts), so showing skips there would need a new read. Left out; a ticket could add it.

### What S3 built, and what differed

S3 is in `crates/regisseur` (`schedule.rs`, `author.rs`, `schedules_pass` and `schedule_op` in `serve.rs`), `crates/webapp` (`api.rs`) and `web/` (`SchedulePage.tsx`, `Tickets.tsx`'s Recurring section, `TicketForm` with `schedule`). The design held, with these choices:

- **The file.** `schedules/<name>.md`, the front matter as above (`title`, `role`, `repo`, `cron`, `tz`, `state`, `followed_by`, `paused`) and the template as its body. `Schedule::parse` checks the file alone (fields, cron, zone, state, the ticket schema for title, repo, role and text, the name); `Instance::check_schedule` checks what needs the instance (the role and repo, `followed_by` a role that delivers messages). Anything else in the front matter is refused. A file that fails either gets a `schedule.invalid` event (once per error) and makes no runs; the `schedules` op lists it with its `error`, and the Recurring row and the schedule's page show it, with Delete.
- **Ops.** `write-schedule` (`name`, `title`, `text`, `repo?`, `role?`, `cron`, `tz?`, `state`, `followed_by?`; `paused?` is taken if sent and kept as it was if not, so an edit never un-pauses), `pause-schedule`, `resume-schedule` and `delete-schedule` (`schedule`), viewer-only, and `schedules` to read them: each schedule with its template, `next` (none while paused), `last` and `last_ticket`, and `runs` (the tickets with its `origin`, newest first, at most 50, with `state` and `reason`). Each change is one commit, `schedule <name>: written|edited|paused|resumed|deleted`, by regisseur's App, and a `schedule.changed` event. A write rewrites the file from the fields, so a comment a human put in its front matter is not kept by an edit in the app; pause and resume change only `paused`. No channel or type carries a schedule, so an agent can't write one.
- **What an edit means, in `schedules.json`.** Each schedule's kept state gains the cron and zone it was worked out under, and whether it was paused. A schedule with nothing kept, one resumed, or one whose cron or zone differs is started from now (its latest time at or before now is taken as dealt with), whoever changed the file: the op does it at once, and the pass does it for an edit made on GitHub. Its last run and ticket are kept. What's kept of a deleted schedule is dropped on the next pass, so one added again under the name starts from now. A paused schedule is looked at for nothing, so it records no skips.
- **`instance.toml`.** `[[schedules]]` is parsed only to be ignored; `regisseur check` warns, pointing to the work repo. `regisseur check --work DIR` also checks the schedule files and prints each with its next run.
- **The instance op** no longer says `schedules`; the web app's Instance tab has no Schedules cards. `GET /api/schedules` is the `schedules` op.
- **The web app.** The board's **Recurring** section (name, title, the cron in words, the next run, a `paused` chip) and **New schedule** beside **New ticket**; `/tickets/schedules/<name>` with Edit, Pause or Resume, Delete, the template rendered and its runs linking to their conversations; `TicketForm` with cron (its words shown as typed), zone, state and followed by added, and no Queue or draft; "made by schedule <name>" links to the page.

## Open questions

1. **Pausing.** *Built in S3.*
2. **Noise.** If a daily check opens many small pull requests, a run could instead gather a week's
   findings. Decided by what S4 shows.
3. **No lead running.** If runs go unwatched because no lead is up, a schedule could start one
   (a lead ticket) for the run. Waits for S4 to show it's needed.
