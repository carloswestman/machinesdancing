# Build order

What we build, in what order, and where each step stands. [architecture.md](architecture.md) says
what the pieces are; this says when they come.

**In short:** everything for one owner's machines is built and in daily use: agents in their own
µVMs, egress by name with credentials added outside the VM, the message bus, the control plane
taking tickets to merged pull requests, the web app, a lead that proposes tickets, parking,
releases a stranger can install, several instances side by side, a pool of two hosts, and rooms: every conversation a ticket's, with
members and rights. Next: reviews posted with one click, and tickets made on a schedule. The table below is the detailed record: each step, and the milestone
that showed it working. [What's next](#whats-next) is the one place for what isn't built yet:
ranked when it's decided, and otherwise an idea with the need that would make it worth building.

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
| 11. Parking | An agent's VM stops while it waits, keeping its disk, and boots again when a message comes; slots count running VMs. The ability in jete, barre and regisseur; when to park is the instance's policy. | Done: K1, on the home host, on 17 December 2026 ([milestone](design/parking.md#milestone)). Built: `jete stop`/`start` and `barre-vm stop`/`start` (#136), regisseur's parked state, handshakes, policy, wake order, making room and reconcile (#139, #141), and the web app's view of it (#143). On a throwaway ticket, failures on purpose: parked a minute after review and woken 4 s after the review was seen, in the same session; a wake cut short and a park cut short (the VM stopped mid-turn) both came back; with one slot, an idle agent was parked to make room; with the policy removed, a parked agent still woke; with barre down, three tries then `wake-failed`, the slot freed (since #146, never given up: shown, and tried every 5 minutes). The instance parks workers after 10 minutes in review or on a question. Not drilled: a real reboot, and the disk floor (both unit-tested). |
| 12. Several instances | One regisseur and one mime per instance on one host, the host's slots kept by jete, one web app with an instance picker, the Instance tab. | Done: P0, on 24 December 2026 ([instances.md](design/instances.md#two-instances-on-one-host)). Built: mime and regisseur per instance (#186, #189, #191), the web app's picker and per-instance routes (#192, #194), host slots in jete and one slot count for all the work (#188, #198), the Instance tab (#199), `drill-instances` (#197). Drilled with two instances on one host: separation (a send to another instance's VM refused), each agent with its own instance's token, a restart of one regisseur leaving the other's agents running. |
| 13. The pool | A second host, and both instances on it (P2): regisseur places agents by free slots and reaches the other host over SSH; credentials minted on the home host; agents' messages through a mime relay; the web app reads every host's barre through a forwarder unit. | Done: P1, on 26 December 2026 ([pool.md](design/pool.md#p1-in-detail-a-second-host)). Built: the list of hosts and placement (#202), the mime relay (#201), the SSH transport and credentials (#205), every host's barre in the web app (#209, then #219), and the fixes the drill found: the Ansible facts (#216), a loop that waited on a down host (#221, #225), the health indicator (#222), a removal waiting on a down host (#220). Drilled on two hosts: a ticket placed on the second host by free slots, its VM, relay, credentials (through sudo) and egress there; parked and woken there; its egress in the web app; the link to it cut for 2.5 minutes mid-turn: the host unreachable and back, its agent kept, the cut turn ended and redone once, and the web app answering within 0.13 s throughout. |
| 14. Rooms and conversations | A conversation per ticket with members and rights, enforced by mime and made by regisseur from the instance's template; direct messages only for the control plane. In the web app, Messages holds the conversations (thread, event lines, facts and timeline) and Tickets is the planning board. A lead attached to a ticket as a follower. | Done by 31 December 2026 ([rooms.md](design/rooms.md), [conversations.md](design/conversations.md)). Built: mime's rooms (#241), the viewer's rooms (#242), regisseur's templates and memberships (#243), waking and asks (#244), the web app's rooms and Messages console (#245, #247), closed types refused only for members they'd wake (#248), the attach config holding the room types (#250), room names decoded in the API (#251); proposals that stop waiting (#254), the conversation view (#255), the planning board (#257); followers (#258). Tried live on two instances: a lead asking in its room and the answer clearing the wait, a lead proposing a ticket and its worker room made with the right members, a lead's review posted in its room. |

Steps 3 and 4 finish together: step 3 is done when a real task, from a ticket written as for a
person, ends in a pull request that the human reviews and merges. That needs step 4.

## What's next

The one place for what isn't built. **Next** is decided and ranked. **Ideas** wait for the need
in their last column. Nothing here is a promise: an idea is built when its trigger shows in real
use, or when it's picked.

**Next, in this order**

| What | Why | Where |
|---|---|---|
| A lead that assists | The lead follows the work and the human acts on its proposals with one click. A1 (the lead reading a ticket's questions) is rooms' follower member. Now A3: **Post** on a proposed review posts it on GitHub as regisseur's App, after checking the head hasn't moved. A2 (proposed answers) when answering workers by hand drags. | [lead-assists.md](design/lead-assists.md) |
| Scheduled tickets | A ticket made from a template in the instance on a timer, queued or as a draft, one per scheduled time, none while the last run is open. The need: a daily check of a pipeline's output quality that opens a pull request improving it. The foundation for every recurring task. | [schedules.md](design/schedules.md) (S1 regisseur and S2 web app built; S3 schedules in the work repo, read and edited from Tickets; S4 a week of real runs) |
| Local models | The model API is the one thing that still leaves the owner's machines. The lab has measured models on a pool host (speed, context, tool calling, agent tasks). Not about tokens: the subscription isn't running out. The capability first: any role can run on a local model, started like a role on Claude Code, through a second harness adapter (OpenCode), the model per role, a narrow door to the model server and a held credential. What a model is good enough for changes as models do. M1 a worker: **done**, drilled on 1 January 2027 (a worker on a local model took a ticket to a merged pull request). Next M2 a lead, M3 side by side. | [local-models.md](design/local-models.md#m1-in-detail-a-worker-on-a-local-model) (M1 designed: barre endpoints, held credentials, the OpenCode harness, the drill) |
| Verified delivery | Merging and deploying wait on the human because nothing independent of the agent verifies its work. An independent test runner (also CI), a reviewer role and merging by rule for low-risk classes, staging with scripted drills, automatic deploy with drain and rollback. Absorbs "what a lead needs to review and command". | [verified-delivery.md](design/verified-delivery.md) (notes) |

**Ideas, each with the need that would make it worth building**

| Idea | What it is | Trigger |
|---|---|---|
| Operating | Agents that operate as well as build: read what they may, propose changes, later act within approved limits. Unrefined notes, not a plan. | A recurring task needs to read a running system, not only code. Notes in [operating.md](design/operating.md). |
| Backups and a tested restore | Each instance's record, regisseur's state and the instance checkouts live on the home host's disk. | Losing the history starts to matter more than the cost of keeping it. |
| Agents that work for the owner | An instance whose roles do things for the owner (a researcher, an operator) and deliver messages and files, with recurring work from a scheduler. | After the local-models spike says which roles a local model can hold. Notes in [local-models.md](design/local-models.md#agents-that-work-for-the-owner). |
| Images per role or instance | One guest image carries every tool for every role: 12 GB, about 15 minutes to build per host. A role names its image, built from a shared base plus that role's tools; not an image per ticket. Notes in [local-models.md](design/local-models.md#images-per-role). | An instance needs something heavy the others don't, image size or build time hurts, or local models need a second harness in the image. |
| Deploys that never cut a turn | Drain (start no new turns, let running ones finish, then restart), then turns that survive a regisseur restart (run detached in the VM, reattached after). | Cutting turns at deploy starts costing real work. Today a cut turn resumes its session and loses little. |
| Notifications | A push when something needs the human: a question, a review, a block. | The owner misses things while away from the page. |
| Voice with the lead | Speech to text and text to speech on a pool host: push-to-talk in the web app, the lead's reply as a short spoken summary beside the full text. Speech becomes text in the human's inbox; no new primitive. CPU first; a GPU if the first version shows it's needed (hands-free listening, voice quality). Needs HTTPS (browsers allow the microphone only on secure pages). | The owner wants to steer the lead away from the desk. |
| One view of every instance | The "All" view [instances.md](design/instances.md) planned: one graph and one timeline across instances, grouped or coloured by instance. | A third instance, or switching instances to see what's going on. |
| Taking a host out without a deploy | Today a host leaves the pool by editing the pool and deploying. A cordon (no new agents placed there, existing ones left or moved) would do it at once. | Hosts taken out for maintenance more than occasionally. |
| The web app's own security | HTTPS (also lifts the browser's six-connection limit on tabs) and a login. | More than the owner can reach it, or the tab limit bites. Designed: [web-app.md](design/web-app.md#later). |
| The home host going away | The pool's first open question: every regisseur, mime and the web app run on the home host. From a documented move to a standby. | After backups; when a home host outage costs work. |
| Roles beyond worker and lead | Reviewer, monitor, tester, platform operators; workflows and prompts improved. | A task the owner keeps doing by hand that a role could take. |
| Placement beyond free slots | A role that needs the GPU host's model nearby; a cache disk per repo for faster first turns. | Local models, or first turns measured slow. |
| Cost and budget per instance | Tokens and turns per instance and role, over time. | More than one instance's spend matters. |
| A self-hosted forge | Tickets and pull requests off GitHub, behind the same interfaces. | Owned, not rented, all the way. Large. |
| Open to others, a second pass | The try-it path, guides a stranger follows, releases, once the big pieces settle. A showcase mode for the graph (moving, draggable) for demos; the everyday graph stays calm. | A talk, or a first outside user. |

**Designed earlier, waiting for a need**

| Design | Where |
|---|---|
| Agents proposing skills (instructions step 4) | [instructions.md](design/instructions.md) |
| jete M4 (snapshots, a warm pool) | [jete.md](design/jete.md#milestones), [parking.md](design/parking.md#prewarming-is-a-separate-question) |
| Skills on a read-only disk per role | [architecture.md](architecture.md#knowledge-skills) |
| Signed commits, by the host per VM | [repo-access.md](design/repo-access.md#later-signed-commits) |
| *Before* rules, such as tests passing before `ready-for-review` is accepted | [architecture.md](architecture.md#workflows-events-rules-and-actions) |
| Dependencies (`after`) and priority, schedules, archiving finished tickets | [regisseur.md](design/regisseur.md#later-and-how-it-fits) |
| Connectors: Jira or GitHub Issues as trackers | [architecture.md](architecture.md#connectors) |
| Production access through `request-action`, approved per action | [regisseur.md](design/regisseur.md#later-and-how-it-fits) |
| Agent to agent (mime B2) | [mime.md](design/mime.md#milestones). In question: direct channels would let one agent's words reach another unseen by the human. |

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

- **`drill-instances` assumes one host**: it runs `jete exec` and reads barre's credentials on
  `MD_HOST` only, so with agents on another host it counts none of them and skips `separation`,
  `tokens` and `restarts`. P2's cross-host checks were run by hand.
- **A first turn redone starts a new session**: with no session yet to resume, the redo of a cut
  first turn (a regisseur restart, a cut link to a host) or a failed one (no result printed)
  begins a new one, with the preamble and the turn's messages again (the task), but not what the
  cut turn had done; the agent is told to check git and the pull request. Later turns resume
  their session.
- **A wake waiting for a slot isn't shown**: the agent reads "parked", with the message in its
  inbox, until a slot frees. Rare with seven slots; to show if it happens.
- **What a lead reads first** ([lead.md](design/lead.md#open-questions), question 4): each lead
  starts from nothing and spends turns finding its way around the project.
- **A stale look can flap a host's reachability**: a look asked before a call found the host down,
  answered before it died, marks it reachable again until the next look fails (two extra events).
- **Two tests flake about once in twenty runs.** `regisseur`'s `tests/ssh.rs`, against a real sshd:
  the frozen-link timeout and the credentials-on-stdin tests failed together in one run of twenty
  (the earlier first-call flake there was fixed). `webapp`'s
  `a_fresh_stream_starts_barre_from_the_last_hour` takes the first request barre's fake sees as the
  stream's, but with metrics on, the metrics reader can ask first: the race #222's fix closed for
  mime's reader, not for barre's. Waiting for the stream's request by its shape would fix it.
