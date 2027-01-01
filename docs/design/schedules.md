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

A schedule is configuration, reviewed like the rest of the instance. In `instance.toml`:

```toml
[[schedules]]
name = "quality-check"                 # unique in the instance; the ids' prefix
template = "schedules/quality-check.md"
cron = "0 7 * * 1-5"                   # five fields: minute hour day month weekday
tz = "UTC"                             # an IANA zone; default UTC
state = "queued"                       # or "draft": the human queues each run
```

The **template** is a ticket file in the instance repo: front matter (`title`, `repo`, `role`) and
the text. `{date}` in the title or the text becomes the run's date (`2027-01-04`). Not the work repo:
what runs by itself on a timer is the instance's configuration, changed only by a reviewed pull
request.

`regisseur check` refuses: an unknown or malformed `cron`, an unknown `tz`, a missing or unparseable
template, a role or repo the instance doesn't have, a `name` that isn't id-safe or is used twice,
and `state` other than `queued` or `draft`.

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

### Who hears about a run

No one more than for any ticket: a queued run shows on the board and in Messages once it starts,
and the ticket's room has its members as usual. A lead follows a scheduled ticket the way it follows
any other, with **Follow with**. Notices when a run is skipped or fails wait for the need.

## In the web app

- **The Instance tab** lists each schedule: name, when (the cron in words where it's simple, else
  as written, with the zone), the next run, the last run and its ticket, and the runs skipped.
- **A ticket made by a schedule** says so where a proposed ticket says who proposed it: "made by
  schedule quality-check", linking to the Instance tab.
- A `nothing-to-do` reads in the conversation like the other system messages, and the finished
  ticket shows its reason on the board.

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
| S1 | Schedules in regisseur | `[[schedules]]` loaded and checked; a run written at its time with its id, `origin` and `state`; a second pass makes nothing; a run skipped while one is open; after downtime only the latest missed run; `schedule.ran` and `schedule.skipped` recorded; `nothing-to-do` ends a scheduled ticket and is refused on another. All driven by the test clock. |
| S2 | The web app | The Instance tab lists the schedules with next and last runs; a scheduled ticket says which schedule made it; `nothing-to-do` in the conversation. |
| S3 | First real schedule | One instance runs a daily schedule for a week: runs made on time, none doubled, one skipped while its pull request was in review, and at least one `nothing-to-do`. |

## Open questions

1. **Pausing.** Today a schedule is turned off by removing it from the instance. A pause in the web
   app waits until a schedule needs turning off faster than a pull request.
2. **Noise.** If a daily check opens many small pull requests, a run could instead gather a week's
   findings. Decided by what S3 shows.
