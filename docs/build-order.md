# Build order

What we build, in what order, and where each step stands. [architecture.md](architecture.md) says
what the pieces are; this says when they come.

**In short:** everything for one team on one host is built and in daily use: agents in their own
µVMs, egress by name with credentials added outside the VM, the message bus, the control plane
taking tickets to merged pull requests, the web app, a lead that proposes tickets, parking, and
releases a stranger can install. Next: the control plane's loop made simpler and sturdier, then a
pool of hosts and several teams on one platform; after that, more agent programs and models on
your own hardware. The table below is the detailed record: each step, and the milestone that
showed it working.

The aim is a thin end-to-end slice early (one worker, one ticket, one pull request), then widening.
The first real work is on this repo: machinesdancing is built with machinesdancing, as soon as it
can do a task end to end. Which repos an agent works on is configuration, not code, so the same
harness can work on other repos later ([instances.md](design/instances.md)).

| Step | Delivers | Status |
|---|---|---|
| 1. jete M2: Network | A µVM's network link reaches only the addresses it's given, and nothing on the host, the LAN, the tailnet or other µVMs. No allowlist by name in jete: that is the gateway's job. | Done. |
| 2. barre G1: By name | The egress gateway: allowlist by name and port, logging. | Done. |
| 3. One agent in a µVM | An agent program (Claude Code or OpenCode) in a guest image, reaching its model through barre, doing a task started by hand. | Done: Claude Code in the guest image, behind barre ([claude-code.md](guides/claude-code.md)). |
| 4. Repo access | The agent works with git and `gh` as a developer does, on the repos its instance names, as a GitHub App for its role: [repo-access.md](design/repo-access.md), configured by the instance: [instances.md](design/instances.md). | Done: the first ticket became #29, opened by the agent and merged by the human ([milestone](design/repo-access.md#milestone)). |
| 5. barre G2: Credentials | barre adds the GitHub and model credentials on the way out, so the µVM holds no secret at all. | Done: the Claude and GitHub tokens are set by barre; a ticket became #35 with neither in the µVM ([milestone](design/barre.md#milestones)). |
| 6. Bus (mime) | The `mime` CLI in the µVM and the host bus, with channels and schemas from configuration; messages delivered to the agent between turns. | Done: on a real ticket the agent asked the human, got the answer between turns, and opened #43, then sent `ready-for-review` ([milestone B1](design/mime.md#milestones)). |
| 7. Control plane (regisseur) | The work repo, the workflow engine with its first rules, the GitHub connector, spawning on tickets with a `task` message. The runner, with the Claude Code harness adapter. The first slice that runs without a human starting it. | Done (R1 and R2), on hemlock, on 29 November 2026. R1: a queued ticket became pull request #53, which the human merged, with no one starting or cleaning up after it; a missing pull request got `not-ready`, and a spent turn budget ended `blocked` ([milestone R1](design/regisseur.md#milestones)). R2, on the ticket `guide-blocked` (#57): a merge into `main` was merged into the branch by regisseur; a conflicting one reached the agent as a `conflict`; a requested change reached it as a `review`, and the fix went back to review; the human merged and the ticket was done, the µVM gone, in three turns and about 26,000 tokens ([milestone R2](design/regisseur.md#milestones)). Built: regisseur, its runner and the Claude Code adapter ([regisseur.md](design/regisseur.md); running it: [regisseur.md](guides/regisseur.md)). Next: step 8, the human's view. |
| 8. The human's view | The web app: agents running, their messages and connections, live; answering an agent as the human. | Done: W1 to W4, on hemlock and the human's laptop, by 30 November 2026 (W1: on hemlock, from the laptop: the tickets, a ticket's conversation and the live stream; a wrong `Host` or `Origin` refused; a µVM refused by barre; W2: the human answered an agent's question and stopped a ticket from the app, each in the records with `via: "viewer"`, and a `POST` without the token or from another origin refused; W3: on a day of real tickets (2026-11-29, 15 tickets, 28 turns) the dashboard's numbers agreed with `regisseur ls`, regisseur's event record and mime's log, after one miscount fixed, and the page was looked at rendered, wide and narrow; W4: on the real ticket `w4-steady` a message mime refused was drawn stopping on its edge and listed in Needs you, the second was accepted; a question, a block and a refusal were checked unmistakable by the human, live and in replay; each ticket has its timeline; a replayed day of 140 tickets at 720× held 60 fps in Chrome on a Mac and 57 fps at 4× CPU throttle, with nothing on the page moving; reduced motion checked; the style guide is in the repo) ([milestones W1 to W4](design/web-app.md#milestones)). Designed in [web-app.md](design/web-app.md), milestones W0 to W4. Next: step 10, the lead. |
| 9. Widening | More rules, more harness adapters (OpenCode first), the Jira connector, a skills disk, jete's daemon and speed (snapshots, a warm pool) when spawning on demand needs them. | Not started. |
| 10. The lead | Tickets written and queued from the web app; notes to a running agent; then a `lead` role the human works with there, which proposes tickets as drafts and reviews pull requests with evidence, all as drafts the human acts on. | Done: L1 to L4, by 3 December 2026 ([milestones](design/lead.md#milestones)). L1: tickets written, edited and queued from the web app (#99, #101). L2: notes to a running agent, and its replies (#104, #105). L3: proposed tickets as drafts (#106), the `lead` role in regisseur (#112), and the Lead tab (#115). L4: a headless Chromium in the guest image (#117), and the lead's proposed reviews (#118). Since then: the lead approves only a change that leaves things better, not one that merely meets its done-when (#121); the Graph names and draws a lead right, live and in replay (#122, #123); the Lead tab says which slot the lead holds (#124). Designed in [lead.md](design/lead.md). |
| 11. Parking | An agent's VM stops while it waits, keeping its disk, and boots again when a message comes; slots count running VMs. The ability in jete, barre and regisseur; when to park is the instance's policy. | Done: K1, on hemlock, on 17 December 2026 ([milestone](design/parking.md#milestone)). Built: `jete stop`/`start` and `barre-vm stop`/`start` (#136), regisseur's parked state, handshakes, policy, wake order, making room and reconcile (#139, #141), and the web app's view of it (#143). On a throwaway ticket, failures on purpose: parked a minute after review and woken 4 s after the review was seen, in the same session; a wake cut short and a park cut short (the VM stopped mid-turn) both came back; with one slot, an idle agent was parked to make room; with the policy removed, a parked agent still woke; with barre down, three tries then `wake-failed`, the slot freed (since #146, never given up: shown, and tried every 5 minutes). The instance parks workers after 10 minutes in review or on a question. Not drilled: a real reboot, and the disk floor (both unit-tested). |

Steps 3 and 4 finish together: step 3 is done when a real task, from a ticket written as for a
person, ends in a pull request that the human reviews and merges. That needs step 4.

## Designed, not built

The steps above are built. The design docs describe more than that; this is all of it, so "what's
left" has one place to look. Not all of it will be built: each waits for a need.

**Next, in this order**

| Design | Where | What it is | Notes |
|---|---|---|---|
| Open to others | [open-source.md](design/open-source.md) | Binaries, configuration templates and a script to try it: nothing personal in this repo (a pool repo and templates), releases with checksums, a getting-started guide followed on a clean machine | First: the pool's second host is installed the stranger's way. |
| What an agent is told | [instructions.md](design/instructions.md) | Role instructions and skills from the instance, the contract generated from what's enforced (schemas, channels, lifecycle); no skills in the image | Steps 1–3 built (#150, #152, #153, #154): instructions and skills come from the instance. Step 4, agents proposing skills, waits for a need. |
| Reconciling | [reconcile.md](design/reconcile.md) | regisseur decides from what's true now, each pass, instead of from events and handshakes: one owner per piece of state, flags worked out from facts, turns started by regisseur, one clock | Step 1 is `ready-in-review`. Steps 3–4 before the pool: several hosts make events less reliable. |
| The pool | [pool.md](design/pool.md) | One owner's machines as one capacity: slots per host, a daemon per host, placement by regisseur, one web app over all of them | Starts with a second host (a 32 GB Ubuntu machine that also serves a local model). Needs jete's M3, second part. |
| Several instances | [instances.md](design/instances.md#several-instances), on the pool | regisseur once per instance, an instance picker in the web app | After the pool. All instances on a pool are the same owner's. |
| Local models | [pool.md](design/pool.md#local-models-later) | Roles on a model served by a host (llama.cpp), through an OpenCode adapter and a narrow barre rule | Later. |

**In question**

| Design | Where | Why in question |
|---|---|---|
| Agent to agent (mime B2) | [mime.md](design/mime.md#milestones) | The lead and the workers already work together through regisseur: `propose-ticket`, `notify-proposer`, and reviews that reach a worker through GitHub and `send-review`, with the human between them. Direct channels would let one agent's words reach another unseen by the human. Reviewers, workflows and parallel agents were designed on B2, and may not need it. |
| Reviewer role, workflows, parallel agents | [regisseur.md](design/regisseur.md#later-and-how-it-fits) | The lead's proposed review covers the reviewer for now. Stages and parallel agents wait for work that needs them. |

**Later, when a need shows**

| Design | Where |
|---|---|
| jete M4 (snapshots, a warm pool), and a cache disk per repo for faster first turns | [jete.md](design/jete.md#milestones), [parking.md](design/parking.md#prewarming-is-a-separate-question). M3 comes with parking and the pool, above. |
| Skills on a read-only disk per role, and agents proposing skills | [architecture.md](architecture.md#knowledge-skills) |
| Signed commits, by the host per VM | [repo-access.md](design/repo-access.md#later-signed-commits) |
| *Before* rules, such as checking that tests pass before `ready-for-review` is accepted | [architecture.md](architecture.md#workflows-events-rules-and-actions) |
| Dependencies (`after`) and priority, schedules, archiving finished tickets | [regisseur.md](design/regisseur.md#later-and-how-it-fits) |
| Connectors: Jira or GitHub Issues as trackers | [architecture.md](architecture.md#connectors) |
| Production access through `request-action`, approved by the human per action | [regisseur.md](design/regisseur.md#later-and-how-it-fits) |
| Harness adapters beyond Claude Code (OpenCode first) | [architecture.md](architecture.md#harnesses-plug-and-play) |
| Web app: an identity layer for more than one human, TLS, notifications, a three.js view | [web-app.md](design/web-app.md#later) |
| barre's durable record | [Known gaps](#known-gaps), below |

## Building the harness with the harness

In the first instance the agent works on the code that contains it. That is safe as long as nothing
the agent does takes effect before the human acts:

- **The agent can't merge** ([repo-access.md](design/repo-access.md#trust-model)).
- **New code runs only when the human installs it.** The host changes only through Ansible, which
  the human applies. A µVM runs the binaries already installed, never the ones it just wrote.
- **No CI runs the agent's code with secrets.** The repo has no CI today, and without the
  `workflows` permission the agent can't add any.
- **Its configuration isn't here either.** The instance that works on machinesdancing lives outside
  this repo, like every instance.
- **Review where it matters most.** A subtle change to barre's policy code or jete's network setup
  is the hardest to catch. The first tickets are elsewhere: docs, scripts, tests.

## Step 5: barre G2

Done. The µVM holds no secret: barre sets the Claude token and the GitHub App's token on requests
to the names whose rules give them ([barre.md](design/barre.md#g2-credentials)). The two questions
it left open are answered: a subscription token is added this way like an API key would be, and
git over HTTPS fetches and pushes through it without change.

## Known gaps

Small things that don't block a step, recorded so they're not forgotten.

- **A regisseur restart during an agent's first turn loses its task**: the turn is redone with only
  "carry on", in a new session. A deploy that restarts regisseur can do it. Ticket
  `turn-cut-short`.
- **A wake waiting for a slot isn't shown**: the agent reads "parked", with the message in its
  inbox, until a slot frees. Rare with three slots; to show if it happens.
- **A wake that keeps failing isn't in the web app's Needs you yet.** regisseur tries it again
  every 5 minutes and shows it (`wake_failing` in `regisseur ls`, the event
  `agent.wake-failing`); the web app is to show it in Needs you, with the reason and no button:
  waking is the system's job.
- **barre keeps no durable record.** Its viewer holds recent lines in memory, so a replayed day
  shows only the connections barre refused, which `/api/history` keeps.
- **What a lead reads first** ([lead.md](design/lead.md#open-questions), question 4): each lead
  starts from nothing and spends turns finding its way around the project.
- **The Lead tab:** `LeadDrafts` takes `slots` and `queue` props it doesn't use, and the slot line
  appears only once the ticket list loads, moving the page below it down by a line.
