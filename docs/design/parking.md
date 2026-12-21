# Parking — design

**Parking** stops an agent's VM while it has nothing to do and keeps its disk, so it gives back its
memory and its slot; **waking** boots it again from that disk when there's something for it. The
agent doesn't notice: its next turn starts as every turn does. Built, and on for workers in this
repo's instance: [build-order.md](../build-order.md), step 11. It answers
[regisseur.md](regisseur.md#open-questions)'s questions 1 (waiting VMs) and 2 (after a reboot),
and architecture's question 9 ([architecture.md](../architecture.md#open-questions)).

## Why

- **Waiting holds a slot.** Slots are global and count running VMs. A worker whose pull request
  waits for the human, or a lead waiting for a note, keeps its VM and its memory: two tickets in
  review on a two-slot host stopped the queue (December 2026), and a lead left open idled for a
  week holding one.
- **A reboot loses everything in flight.** VMs don't survive the host's restart, so every
  in-flight ticket ends `blocked: VM gone`.

## What makes it simple

Between turns an agent lives entirely on its disk. Every turn is a separate process: the runner
starts the agent program with `continue` (for Claude Code, `claude -p --resume SESSION`), and the
session, the clone and uncommitted work are files in the VM. Nothing in the VM's memory has to
survive from one turn to the next. So parking needs no memory snapshot: **stop the VM, keep its
disk; boot it again, and continue the session**. A boot takes about 1.7 s, and from an agent
spawned to its first turn starting was about 3 s on real tickets (December 2026).

## The ability and the policy

Two separate things, built in this order:

- **The ability** (the tools): park a VM, keep everything it needs, and wake it with nothing lost.
- **The policy** (the instance): which agents are parked, in which states, after how long idle.
  Nothing is parked unless the instance says so.

## The ability

| Part | What it does |
|---|---|
| jete | **`jete stop ID`**: shuts the VM down and keeps its jail: its disk, its user id, its address and `vm.json`. Its tap device and firewall rules go, as on `rm`. **`jete start ID`**: boots it again from that disk, with the same id, user, address and rules, and reports time-to-ready. `jete ls` shows `stopped`. `rm` removes a stopped VM like a running one. This is the first part of jete's M3 ([jete.md](jete.md#milestones)). |
| barre | Nothing new. A policy is tied to the VM's interface, which goes when the VM stops, so a stopped VM's policy is inert; on wake the VM is allowed again with `barre allow`, as at spawn, with the same rules and credentials. |
| mime | Nothing new in mime, but the VM **stays attached** while parked: `mime send` accepts only attached VMs (a detached one is "no recipient"), so detaching on stop would refuse the very messages that wake it. `barre-vm stop` doesn't detach; its messages wait in its inbox, and regisseur waits on it (`mime wait --for ID` needs no attachment). On wake it's attached again (`mime attach`: the listener is made again, as the VM runs again) with the same role and channels. |
| regisseur | An agent has a new state, **parked**. Parking: the runner is between turns and waiting, so regisseur asks the runner to park, then stops the VM and revokes its barre policy and credentials (it stays attached to mime). Waking: a message arrives in its inbox (regisseur already waits on it), so regisseur starts the VM, allows and attaches it again, and the runner continues the session with what's there, as it would have without parking. Slots count **running** VMs: a parked agent holds none, and waking one waits for a slot like a queued ticket, ahead of new tickets. |
| Events | `agent.parked` and `agent.woken`, with the VM and the reason, in regisseur's record; the web app shows a parked agent as such (the Graph, the ticket, the Lead tab) and the slot line counts it out. |

**After a reboot**, regisseur finds its agents' VMs stopped, with their disks. Each is **woken**, not
left parked: mime's attachments are in `/run`, gone at the reboot like the VMs, and `mime attach` needs
the VM running, so a parked agent would be unreachable (a review or answer refused: no recipient). The
wake goes the normal way, slot-limited and ahead of the queue, with `parked_reason` `host-restart` until
it happens; an agent whose turn was cut short is told so ("your last turn was interrupted; carry on",
as on a regisseur restart). An agent parked before the host booted (`btime` in `/proc/stat`) is woken
too; one parked since is left alone by a regisseur restart. With the policy on, an idle agent is parked
again. No ticket ends `blocked: VM gone` just because the host restarted.

**Disk**: a parked VM keeps its copy-on-write disk, which grows with the clone, the dependencies and
the builds. The host's disk is what limits how many can be parked; `ls` and the web app show each
parked VM's disk size. A ticket that ends removes its VM, parked or not.

## The policy

In the instance, per role:

```toml
[roles.worker.parking]
review = "10m"           # the ticket is in review, between turns: park after 10 minutes idle
question = "30m"         # the agent's waiting_for_answer is set
```

- A state not named isn't parked; no `[parking]` at all, nothing is.
- "Idle" means the runner is between turns, waiting, for that long.
- A lead's VM may be parked by the same mechanism (`[roles.lead.parking] in-flight = "30m"`): the lead
  stays open and keeps its conversation; only its VM stops, and a note wakes it. That differs from
  [lead.md](lead.md)'s first answer ("it isn't parked: it ends"), which predates this design: the
  human decides whether the instance does it.

## Prewarming is a separate question

Parking makes waking cheap; prewarming is about making a **new** agent's first turn fast. The
numbers say booting isn't the slow part (about 3 s from spawn to the first turn starting). The time
goes into the first turn: the clone, `npm ci`, `cargo fetch`, the first build. So:

- **Not a warm pool of empty VMs**: it would save about 2 s.
- **Later, if it's worth it: a cache disk per repo**, read-only, attached at boot like the skills
  disk ([architecture.md](../architecture.md#knowledge-skills)), holding the registry caches and a
  built `target/` from `main`, refreshed when `main` moves. It's measured first: how long the first
  turn spends on dependencies and builds today.
- **Snapshots** (jete's M4) stay where they are, for later: a VM restored from a snapshot shares its
  network identity, random seed and clock with every other copy, which barre and mime would have to
  handle, and parking doesn't need them.

## Milestone

| | Goal | Done when |
|---|---|---|
| K1, **done** 17 December 2026 | Parking on one host | With `review = "1m"` for the worker, a real ticket's worker reaches review and is parked within a minute or two: its VM is stopped (`jete ls`), it holds no slot (the next queued ticket starts), and the web app shows it parked. The human requests changes; the review wakes it, and it addresses the review in the same session, pushes, and is in review again. Rebooting the host with a parked agent and an in-flight one: both come back, and neither ticket is blocked. |

K1 was run on a throwaway ticket, with failures on purpose, rather than waiting for a reboot:
parked a minute after review, woken by a review in 4 s once regisseur saw it (about 30 s of GitHub
polling before that), in the same session each time; a wake cut short (the VM started behind
regisseur's back) stopped again; a park cut short (the VM stopped mid-turn) parked as
`host-restart`, woken, and told its turn was cut short; with one slot, an idle agent waiting on a
question was parked to make room; with the policy removed, a parked agent still woke on its review;
with barre down, three tries, then `wake-failed` with the slot freed (since #146 a failing wake is
never given up: it is shown and tried every 5 minutes). The reboot itself and the disk
floor weren't run on the host; the tests cover both. The web app keeps a parked agent's question
or pull request in Needs you: parking may show, quietly, but never hides what waits on the human.

## Open questions

1. **How long a parked VM is kept** when its ticket stays open for weeks: forever (its disk is the
   cost), or until a limit, after which the ticket is told and blocked.
2. ~~**Waking order**~~ Built so: wakes first, in the order their messages came, then the queue;
   with every slot running, the agent idle longest whose role has a policy is parked to make room.
3. **The lead's parking** default: off until the human turns it on.
