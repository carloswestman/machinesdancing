# Reconciling — design

regisseur decides from **what is true now**, every pass, instead of from **what happened**, one
message or handshake at a time. Proposed, not built. This doc names the state regisseur keeps,
who owns each piece, which pieces should be worked out instead of remembered, and the order to move
them in, one ticket and one drill at a time. It changes how regisseur works inside, not what it
does: tickets, their states, mime, jete and the events the web app reads stay as they are.

## Why

The bugs of December 2026 had one shape. Something happened once, and a decision depended on
catching it at the right moment:

| Bug | What was missed |
|---|---|
| A message lost after a wake (`lost-message`, #159) | A wait regisseur gave up on took the next message from the inbox, and nothing handed it on. |
| A `ready-for-review` in review never checked (`ready-in-review`) | `ready` is set by a message, and cleared only by a check that runs only in-flight. An agent with one never parks. |
| A stale `ready` sent a ticket back to review mid-turn | The same flag, checked after a review had overtaken it. |
| A wake loop that kept saying "VM not running" (#146) | regisseur's own work in a parked agent's VM was started without the VM being up. |
| A parking test that failed now and then (`flaky-park-test`) | The test slept and raced whole seconds of the real clock. |

Each was fixed where it showed. They keep coming because the design invites them: a flag set by
one event and cleared by another goes wrong whenever the second doesn't come, comes twice or
comes first. The pool (several hosts, [pool.md](pool.md)) will make events less reliable, not
more. The way out is the one Kubernetes controllers take: events only say "look again", and each
look compares what is known with what should be, and does what's missing.

## What already works this way

- **Tickets.** Each pass, `lifecycle::decide` takes a ticket, its agent, its pull request and its
  VM, and returns what to do (`Do::Set`, `CheckReady`, `Remove`, `Block`). It's a pure function,
  tested on tables.
- **Parking's policy.** `parking::Policy::due(state, agent, now)` is pure, and takes the time as
  an argument.
- **VMs after a reboot.** `reconcile_vms` compares each agent's record with what jete says is
  running, and fixes the difference.
- **Reading inboxes,** since #159. A reader keeps its place, "read up to here", and mime keeps
  messages until they're acknowledged. A missed wait loses nothing.

## What doesn't

**Flags set by one event and cleared by another**, kept in memory or in the agent's record:

| State | Set by | Cleared by | Could be worked out from |
|---|---|---|---|
| `ready` | a `ready-for-review` | a check, only in-flight | the newest `ready-for-review`'s id against `checked` and the last review sent (`ready-in-review`) |
| `asking` | asking a runner to park | its answer | gone with the handshake (below) |
| `busy` | a runner answering `Busy` | 30 s passing | gone with the handshake |
| `wakes` | a runner saying `WakeNeeded` | a wake | "parked, and has messages, or regisseur's own work, waiting" |
| `woken_for` | a wake for regisseur's work | parking again | "awake for regisseur's work, and it's done" |
| `hold.wake_sent` (runner) | saying `WakeNeeded` once | `Go` | gone with the handshake |
| `skipped`, `said` | saying something | 10 minutes passing | fine as they are: they only quiet repeated messages |

**Two owners of one agent.** The runner keeps its own copy of the agent and sends it back to
replace regisseur's copy of some fields (`Report::Progress`: session, seen, pending, turns, tokens,
in_turn, turn_messages and more). regisseur owns the rest. Each sees the other's fields only as
they were at the last report.

**A handshake for parking and waking.** Whether an agent is between turns is known only to its
runner, so parking asks it (`ParkIfIdle`), it answers (`ParkReady` or `Busy`), regisseur stops the
VM, and a later `WakeNeeded`, a wake and a `Go` bring it back. Each step can arrive late, twice or
not at all, and each needs its own timeout or guard.

**The clock read where it's used,** `crate::epoch()` and `Instant::now()`, so tests sleep to make
time pass.

## The target

1. **Events only start a pass.** A message, a review, a timer or a runner's report wakes the loop.
   No decision rests on one event alone. Every decision can be made again from what's stored.
2. **Each pass looks, decides, then acts.** It looks at what's known: the tickets, the agents'
   records, what jete says is running, each inbox's place in mime, and the pull requests and
   reviews on GitHub. Pure functions decide what's missing, per ticket and per agent. Then it
   acts.
3. **Actions are safe to repeat.** Starting a VM that runs, stopping one that's stopped, or checking
   a `ready` already checked does nothing. An action's result is learned by looking again, not by
   trusting the action's reply.
4. **One owner for each piece of state.** regisseur owns the agent's record, and is the only one
   that writes it. A turn is a task regisseur starts with the messages it's for, and it reports
   facts back: the turn started, the turn ended with this outcome. It decides nothing.
5. **Work things out instead of remembering them.** Whether a `ready` counts, whether an agent is
   idle, whether it should be parked or woken: functions of stored facts, not flags.
6. **Time is an input.** regisseur reads the time from one clock it's given. Tests set it instead of
   sleeping.

What disappears: the parking handshake (`ParkIfIdle`, `ParkReady`, `Busy`, `WakeNeeded`, `Go`),
`asking`, `busy`, `wakes`, `wake_sent`, and the runner's copy of the agent. Parking becomes "idle
by the policy, and not in a turn", both known to regisseur, because it started the turn and was
told when it ended. Waking becomes "parked, with something to do".

## The order

Each step is a ticket with tests on tables of facts, and a drill on the host. Each leaves regisseur
working, with the same events.

1. **A `ready` counts by message id** (`ready-in-review`, queued). The first flag worked out
   instead of remembered.
2. **One clock.** `Regisseur` and the runner read the time from a clock they're given: the real
   one in service, a settable one in tests. The parking tests stop sleeping.
3. **regisseur reads the inboxes** (built). One wait per agent, with its place from #159, feeds the loop.
   Messages go into the agent's record (`pending`) there, not in the runner. The runner no longer
   reads mime.
4. **Turns are started by regisseur.** When an agent is active, its VM runs, it's in no turn, and it
   has messages pending, regisseur starts a turn task with them. The task reports `started` and
   `ended`. The runner as a long-lived loop, its copy of the agent, and the parking handshake go.
   Parking and waking are decided each pass from the record and the policy. This is the big step:
   do it alone, with the parking drills from [parking.md](parking.md) and the `lost-message` drills
   again.
5. **Waking for regisseur's own work** (`needs_vm`, `woken_for`) becomes one more "has something to
   do" in the same decision.
6. **The rest.** Look at the remaining fields (`woken`, `nudges`, `failures`, the wake retry timers)
   and keep what's a fact, and work out what's derived.

Steps 1 and 2 are small and independent. Step 3 prepares step 4.

## Testing

Decisions are pure functions of a snapshot of facts and a time, so most tests become tables: given
these tickets, agents, VMs and messages at this time, these actions. The integration tests (the
`Lab` with a fake host) stay for the parts that talk to processes, with fewer sleeps, because time is
set and turns are tasks the test controls.

## Not in this

- **A rewrite.** Each step replaces one mechanism, behind the same events.
- **Where state is stored.** The agent records and `system-after` stay files in regisseur's state
  directory.
- **The pool.** Several hosts are [pool.md](pool.md)'s. This design is what makes them tractable:
  a pass that looks at each host's VMs can't miss what a lost event would have said.
