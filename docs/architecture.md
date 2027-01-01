# Architecture

The big picture: which tools make up machinesdancing, what each one owns, how they connect and
where things are stored. [PRINCIPLES.md](../PRINCIPLES.md) says what must hold; this says how the
pieces fit together to make it hold. Each tool gets its own design doc when we build it, like
[jete.md](design/jete.md) and [barre.md](design/barre.md).

All the tools here are built and run together; what is designed but not built yet (the pool of
hosts, several instances on one platform, more agent programs, local models) is listed in the
[build order](build-order.md#whats-next).

## What we are building

A team of AI agents that works as a governed system. A human sets direction and holds final
authority. A lead agent, which the human works with, turns direction into tickets. Worker agents each take a ticket, do the
work in their own VM and deliver it as a pull request. The rules of that practice (who may talk to
whom, what an agent may reach, what needs a human's approval) are enforced by the tools around the
agents, not by asking the agents to follow them. Routine steps (updating branches, moving tickets,
syncing clones) are done by the system, not by agents told to remember them.

## The picture

```mermaid
flowchart LR
    human([Human])
    subgraph outside[Outside the host]
        direction TB
        internet[(Internet<br/>model API, registries)]
        product[(Product repos<br/>the code agents work on)]
        sysrepos[(System repos<br/>instance config, work, knowledge)]
        ext[(GitHub, Jira<br/>code host, tracker)]
    end

    subgraph host[Host]
        view[Web app<br/>the human's view: agents, messages, connections]
        cp[regisseur<br/>control plane: workflows, roles, connectors]
        runner[Runner, part of regisseur<br/>runs agent programs, through harness adapters]
        bus[mime<br/>agent message bus: channels, schemas, record]
        gw[barre<br/>egress gateway: allowlist, credentials, log]
        jete[jete<br/>µVM manager]
        subgraph vm1[µVM: lead]
            a1[Agent program<br/>Claude Code] --- s1[mime CLI]
            j1[jete-agent]
        end
        subgraph vm2[µVM: worker]
            a2[Agent program<br/>Claude Code] --- s2[mime CLI]
            j2[jete-agent]
        end
    end

    human -- direction, reviews, merges --> ext
    human -- watches, answers --> view
    view -. reads .-> bus & cp & gw & jete
    view -- sends as the human --> bus
    cp -- create, destroy --> jete
    cp -- start, stop --> runner
    runner -- exec: start, continue --> jete
    runner -- inbox --> bus
    jete -- boots --> vm1 & vm2
    jete -. exec, vsock .-> j1 & j2
    s1 & s2 -- vsock --> bus
    bus <-- events, actions --> cp
    cp <-- connectors --> ext
    cp <--> sysrepos
    a1 & a2 -- network --> gw
    gw -- allowed names --> internet
    gw -- git, by pull request --> product

    classDef built fill:#d1fae5,stroke:#059669,color:#064e3b
    class jete,gw,bus,a1,a2,s1,s2,j1,j2,cp,runner,view built
```

Green: built. Of the outside systems, GitHub is connected and Jira isn't yet. What is designed but
not built is listed in [build-order.md](build-order.md#whats-next).

Agents never talk to each other or to the outside directly. Each VM has exactly two ways out,
both on the host: its vsock channel to the bus, and its network link to the gateway. jete's own
vsock channel to `jete-agent` is a way in, and only the host can use it.

## The tools

Each tool does one job, is usable on its own and knows nothing about the layers above it
(principle 2).

| Tool | Job | Knows nothing about | On the bus | Status |
|---|---|---|---|---|
| **jete** | Runs VMs: images, isolation, disks (including extra read-only ones), a vsock channel per VM, and a network link that reaches only the addresses it's given. | Agents, messages, roles, workflows, GitHub. | Not an endpoint: it sends and receives no messages. | M1 and M2 done, with the egress proxy: [jete.md](design/jete.md). |
| **Egress gateway** (barre) | Every connection a VM makes to the outside world: checks the destination's name and port against the VM's allowlist, adds credentials to approved requests, logs every request. | VMs' internals, agents, messages. It sees connections and a policy per source. | Not an endpoint. | G1 (by name) and G2 (credentials) done: [barre.md](design/barre.md). |
| **Agent message bus** (mime) | Every message between agents, and between agents and the system: delivers it only over a declared channel, checks it against its schema and rules, rejects it with a reason, records it. | VMs, networking, workflows. It sees authenticated senders and typed messages. | It is the bus. | Built: [mime.md](design/mime.md). |
| **Runner** | Runs an agent program in a VM, through the program's harness adapter: starts its session with its first message, continues it with the next, stops it. See [Harnesses](#harnesses-plug-and-play). | Tickets, roles, workflows. It's told which VM, which harness and when. | Not an endpoint: the agent it runs is. | `claude-vm` does it by hand, for Claude Code. Designed as part of regisseur, with the same boundary: [regisseur.md](design/regisseur.md#the-runner). |
| **Control plane** (regisseur) | Composes the others: roles, the work lifecycle, the workflow engine (events, rules, actions), connectors to external systems, spawning and destroying agents. See [How a ticket becomes an agent](#how-a-ticket-becomes-an-agent). | How VMs, connections or messages are implemented: it uses each tool through its interface. | Endpoint `system`. | Built, R1 and R2 done: [regisseur.md](design/regisseur.md). |
| **Web app** | The human's view: the agents running, their messages as they happen, their connections and refusals, their pull requests. Answering an agent, as the human. See [The human's view](#the-humans-view). | Everything below it except their interfaces. Nothing depends on it. | Sends as `human`. | Built: [web-app.md](design/web-app.md); the Lead tab talks with a [lead](design/lead.md). |

The bus and the control plane are named from ballet, like jete and barre. The bus is mime (see
[The bus](#the-bus)). The control plane is regisseur: in a ballet company, the régisseur runs the
performances, keeps the repertoire and calls the cues, so each show runs as set.

Whether the control plane ships as part of jete's daemon or as its own service is left open. What
is fixed is the direction of dependency: the control plane uses jete's library interface, and jete
never depends on the control plane. Keeping that rule makes merging or splitting them later a
packaging decision, not a redesign.

## Where things are stored

Configuration, work and knowledge live in git (principle 15). The control plane doesn't hard-code
how many repos there are: each kind of store below is configured as a repo and a path, so one
repo or five is a configuration choice. The starting layout splits where **who may write** or
**how often it changes** differs, because repo permissions are where the host enforces them
(principle 4):

| Store | Holds | Written by | Read by |
|---|---|---|---|
| **machinesdancing** (this repo) | The tools. Generic: no team's setup in it. | Us | Anyone running it |
| **Instance config** | One team's roles, channels, message schemas, workflow rules, connector settings. | The human | The control plane |
| **Work** | Tickets and their state, one file per ticket, so parallel updates don't conflict. | The control plane, on behalf of agents and the human | The control plane; agents through the bus |
| **Knowledge** | `skills/`: procedures, as skills. `investigations/`: findings, each with its evidence (principle 11). | Agents, by pull request; the human reviews | Every role, for its share |
| **Product repos** | The code agents work on. | Workers, by pull request; the human merges | Their roles |

Git is the source of truth for tickets. An external tracker such as Jira is a mirror kept up to
date by its connector. If people edit tickets there too, the connector turns those edits into
commits in the work repo, so there is still one truth.

## Communication and the record

- **Agents talk over the bus, not through GitHub or Jira.** Questions, answers, progress and
  hand-offs are bus messages.
- **The record is durable** (principle 9). The bus's log is the record of conversation. Work
  (tickets, code, reviews) is recorded in the work repo and the code host. A decision made on the
  bus lands on the ticket or pull request it concerns, and the system does that, not the agent:
  for example, a `decision` message is copied to its ticket by a workflow rule.
- **Messages point at artifacts** (a ticket, a pull request, a file and line) and cite evidence
  (principle 11).

## Workflows: events, rules and actions

Anything that is the same every time is done by the system (principle 13). An agent's prompt holds
its task, not a checklist of bookkeeping it might skip.

- **Events** come from connectors (`main` merged, a review was submitted, a Jira ticket moved),
  from the bus (an agent sent `ready-for-review`), and from the lifecycle (a ticket entered *in
  flight*, an agent was spawned).
- **Rules** bind events to actions: on this event, matching this filter, do this. They are
  configuration in the instance config repo, written per message type, lifecycle transition or
  external event.
- **Actions** are deterministic and done by the system: update a branch, move a ticket, post a
  comment, spawn or destroy an agent, run a command in an agent's workspace through jete.
- **Judgment goes to an agent as a typed message.** When an action needs a decision, the rule sends
  one instead of guessing.
- **Before and after.** *Before* rules check an action or message and can reject it, with a reason
  (principle 6). *After* rules do the bookkeeping.

For example:

| Event | Actions |
|---|---|
| A worker is spawned for a ticket | Clone its product repo in the VM, check out the ticket's branch, mark the ticket *in flight*. |
| `main` is merged | Update every in-flight branch against it. If one conflicts, send its agent a `conflict` message naming the pull request and files. |
| An agent sends `ready-for-review` | Check that its branch is pushed and its tests pass (rejecting the message with the reason if not), open the pull request, move the ticket to *review*. |
| A pull request is merged | Move the ticket to *done*, destroy the worker. |

## Knowledge: skills

Procedures are shared knowledge (principle 12), written as skills: a folder per skill with a
`SKILL.md`, the format Claude Code uses and other agent programs are adopting.

- Each role is given its set of skills (deny by default applies to knowledge too): named in the
  instance, with the role's instructions ([instructions.md](design/instructions.md)).
- The tool skill (mime) comes with regisseur and goes to every role; the role's own are folders
  `skills/NAME/` of the instance repo. The image carries none.
- They're copied into the VM at spawn only, into the directory the harness's adapter names, as credentials are, so jete still knows nothing about
  skills (a read-only disk was the first idea; [instructions.md](design/instructions.md#how-skills-reach-the-vm)).
- An agent that finds a repeatable workflow proposes it as a new skill, by pull request to the
  knowledge repo. The human reviews it like code.

## Connectors

Each external system (GitHub, Jira, others later) gets a connector in the control plane. It turns
the system's events into workflow events, and performs actions on it after the control plane has
checked them. Agents never hold those systems' credentials: they see tools such as "update my
ticket" or "open my pull request", over the bus.

The code host and the tracker are pluggable. GitHub is the first code host; tickets start in the
work repo, with Jira as a possible mirror.

## Where the tools meet

| Boundary | Mechanism | Why |
|---|---|---|
| Host to VM, control | vsock, port 1024: `jete-agent` runs commands (jete's own channel). The control plane uses it for workflow actions in an agent's workspace. | Needs no network. Only the host can connect. |
| Agent to bus | vsock, port 1025. Inside the VM, the agent runs a CLI, `mime` (send a message, read its inbox, list what it may send), taught by a skill. Messages reach a running agent through its runner, between turns ([mime.md](design/mime.md#delivery)). | The host knows which VM a vsock connection comes from, so the bus knows the sender's identity without trusting anything the agent says (principle 7). Every agent program can run a command; nothing runs in the VM between messages. |
| VM to outside | A network link (jete's tap device) whose traffic jete hands, all of it, to the gateway's port. jete owns isolation, the gateway owns the policy; neither reads the other's state ([barre.md](design/barre.md#who-owns-what)). No proxy settings in the guest. | Enforced by the firewall, so an agent that ignores proxy settings still can't get around it (principle 1). |
| System to external systems | Connectors, with credentials held by the control plane and the gateway, never by agents. Branch protection keeps merges for the human. | Principles 7, 8. |
| Configuration | Files in the instance config repo, read by the control plane. | Declarative (principle 15). |

### What reaches a parked agent

A parked agent's VM is stopped ([parking.md](design/parking.md)); it stays attached to mime. What
regisseur has for it is one of three kinds, and each has one way in, so a new message type, role or
step needs no wake code of its own:

| Kind | Examples | How it reaches a parked agent |
|---|---|---|
| A message to the agent | a review, an answer, a note, a conflict; any type, from anyone | regisseur waits on its inbox, parked or not (one wait per agent), puts what arrives in the agent's record and hands it to the runner, and any message (but `proposed`) wakes it. Nothing per type. |
| A setting regisseur puts in the VM | GitHub tokens, mime's config (notes closed) | Put in again at every wake. Never needs a wake. |
| regisseur's own work in the VM, that can't wait for a message | bringing a branch up to main | Through one gate, `needs_vm`: the VM runs, so go ahead; or the agent is parked, so it's woken the usual way (slot-limited, retried), the work is done, and it's parked again if nothing came of it. |

regisseur never runs `jete exec` in an existing agent's VM outside the runner (a turn) or that gate.
jete refusing a stopped VM is right; the gate makes sure it isn't asked.

## How a ticket becomes an agent

regisseur does the orchestration; each step is an action on a tool, through its interface
(principle 13). Spawning isn't a message: no agent can start another. A lead can *propose* a
ticket with a message to `system`, and a rule decides what becomes of it (principle 7).

The work itself is a message. regisseur sends the new agent a `task` from `system`, pointing at the
ticket, and the runner starts the agent's session with it. So the first prompt and every later one
reach the agent the same way, and the assignment is in the record like everything else
(principle 9).

```mermaid
sequenceDiagram
    participant W as Work repo
    participant R as regisseur
    participant T as jete, barre, mime
    participant U as Runner
    participant A as Agent (in its VM)
    W->>R: ticket queued
    R->>R: rule: which role, which repo
    R->>T: VM, egress rules and credentials, channels
    R->>T: mime: task, system → agent, refs the ticket
    R->>U: start the agent (VM, harness)
    U->>A: start a session with its inbox
    A->>T: mime: question, progress, ready-for-review
    T-->>R: events from the bus
    R->>U: continue with new messages (an answer, a conflict)
    U->>A: continue the session
    R->>T: on merge: stop, revoke, remove
```

| Step | Who | Through |
|---|---|---|
| A ticket is queued | the human, or a lead's proposal the human queues | the work repo |
| The role and repo are chosen | regisseur's rules | the instance |
| The VM boots, its egress set, its credentials minted | regisseur | jete, barre (today `claude-vm` and `barre-vm`) |
| Its channels are set; the task is sent | regisseur | mime: `attach`, then a `task` message |
| The agent starts, and continues as messages arrive | the runner, for regisseur | jete exec, mime inbox |
| The work moves through its states | regisseur's rules, on bus and GitHub events | mime, the connectors |
| The agent is destroyed with its access | regisseur | runner, mime, barre, jete |

## Harnesses: plug and play

The harness doesn't depend on which agent program runs in a VM: Claude Code, OpenCode, or
something else. An agent program only has to:

- run on Linux inside the guest image;
- run commands (`mime`, for the bus, as for `git` and `gh`);
- start a session from a prompt, and continue it with another (how the bus's messages reach it);
- read skills (or be pointed at them);
- reach its model over HTTPS (through the gateway, like everything else).

There's one runner, not one per program. What differs between programs is a **harness adapter**: a
file in this repo, `harnesses/<name>.toml`, with the facts about that program:

| | Claude Code, for example |
|---|---|
| Start | `claude -p --output-format json PROMPT`, and where the session's id is in its output |
| Continue | `claude -p --output-format json --resume SESSION PROMPT` |
| Live input (optional) | `--input-format stream-json`, for messages during a run |
| Environment | the placeholder token, `NODE_EXTRA_CA_CERTS` for barre's authority |
| Credentials | which names barre sets which credential on (`api.anthropic.com@claude`) |
| Skills | where the program reads them (`~/.claude/skills`) |
| Image | that the guest image has the program (`scripts/build-rootfs` adds it) |
| Output | one JSON object (`output = "json"`, the default) or JSON lines (`output = "lines"`), and where the session, result, failure and tokens are in it |
| Model (optional) | `{model}` in the start and continue commands, from the role's `model` |
| Files (optional) | configuration the program reads, written in the VM at spawn, with `{model}` and `{endpoint}` in it |

Two adapters exist: `harnesses/claude-code.toml` and `harnesses/opencode.toml`. OpenCode runs on a
model a pool host serves, behind a barre endpoint ([local-models.md](design/local-models.md)): its
adapter uses the three optional rows (JSON lines, `{model}`, a config file written at spawn), which
Claude Code's leaves out, and the role says `model = "..."`
([guide](guides/regisseur.md#a-role-on-a-local-model)).

A role names its harness in the instance (`harness = "opencode"`); the rest is the same. Adding a
program means an adapter file and the program in the image, no change to the runner, regisseur or
mime. So `claude-vm` and an `opencode-vm` aren't two engines: they're the runner with two adapters.
If a program ever needs more than a file can say, its adapter can become code behind the same
interface; files first.

Credentials for the model API are, ideally, added by the gateway, so the agent never holds a key it
could leak. Where a program insists on a local credential, that role gets the narrowest one
available, and the gateway still limits where it can be used.

## The human's view

A web app, on the host, for the human (principle 16). A tool of its own, above the rest: it reads
each tool through its interface, and nothing depends on it, so the system runs without it.

- **Shows** the agents running (jete, regisseur): role, ticket, state, how long. Their messages,
  live, from mime's record. Their connections and refusals, from barre's log. Their pull requests.
- **Acts, narrowly:** answer an agent's question, sent as `human` through mime like any message,
  checked and recorded the same way; ask regisseur to stop an agent. Nothing else. Merges and
  approvals stay where they are, on GitHub (principle 8).
- **Reached** only on one configured address (the host's tailnet address by default, or exactly
  `127.0.0.1` behind an SSH tunnel), as the human, with no login for now. Anyone who reaches it acts as the human, so access to it is as sensitive as the
  human's GitHub account; no µVM can reach it, and every request is checked for its `Host` and
  `Origin`, and every write for a CSRF token.
- **Built** as one Rust binary with a React front end embedded in it, and given each tool's
  narrow *viewer socket* rather than root. Design: [web-app.md](design/web-app.md).

## The egress gateway

The VM's network link reaches only the gateway; the gateway decides what goes further.

- **By name, not address.** The gateway answers DNS with an address that stands for the name, so
  every connection, whatever the protocol, is decided by the name and port it was made for. For
  HTTPS it also checks the name in the handshake (TLS SNI), and for HTTP the `Host` header. It doesn't decrypt TLS, so
  rules apply to whole hosts, not URL paths, until something needs more.
- **It answers the guest's DNS too.** Allowed names resolve; anything else is refused without
  being forwarded, so DNS can't be used to leak data. The gateway decides each connection by the
  name it asks for and connects to that name itself, so a CDN address shared with other sites
  doesn't let those sites in.
- **Credentials.** For allowed hosts that need them (the model API, the code host), the gateway
  adds the credential to requests. That needs it to terminate TLS for those hosts with a
  certificate the guest image trusts; for every other host it only passes bytes through.
- **Everything is logged** (principle 16).
- **One owner.** A VM's egress goes either entirely through the gateway or entirely through jete's
  address allowlist (for development and tests), never split between them.

## The bus

The bus is named mime, from ballet like jete and barre: mime is the fixed vocabulary of gestures
dancers use to talk to each other on stage, where a gesture outside it means nothing.

- **Channels are configuration.** Who may send what type of message to whom. Anything else is
  rejected (principles 4, 5).
- **Messages are typed.** Each type has a schema. A message that breaks its schema or a rule is
  rejected with a reason the sender can act on (principle 6).
- **Identity comes from the connection,** not the message (principle 7). Authority does not travel
  with a message: an agent can't get another agent to do what it was denied.
- **Everything is recorded** and visible to the human (principle 16). Messages and workflow events
  feed the control plane's rules.

## Trust

| Trusted | Not trusted |
|---|---|
| The host, its kernel, and the tools on it (jete, the gateway, the bus, the control plane). | Everything inside a VM: the agent program, the code it runs, the guest kernel. |
| Configuration in git, after human review. | Anything an agent says about itself or another agent. |
| The code host and tracker, for the record and the human's approvals. | Skills and investigations until the human has reviewed them. |

The hypervisor is the boundary (principle 3). Every path out of a VM ends at a host tool that
checks it. [security-model.md](security-model.md) has the threat model: the attacker, each
boundary, what was tested and what doesn't hold.

## Open questions

Questions 1, 3, 4, 7, 8 and 10 are answered and built: [regisseur.md](design/regisseur.md) says
how. They stay here, struck through, with the answer, so the reasoning isn't lost.

1. ~~**Events on the host.**~~ Answered: regisseur polls GitHub and the work repo every minute,
   and correctness rests on its reconcile loop, not on events
   ([regisseur.md](design/regisseur.md#why-a-reconcile-loop)). Webhooks could be added later as a
   signal to run the loop sooner.
2. **Model access.** For now, Claude Code with a Claude subscription, through a token from
   `claude setup-token`, which barre sets on the VM's requests (G2), so the VM holds none
   (`scripts/claude-vm`). Check the subscription's terms before VMs run work for anyone else.
3. ~~**Where the control plane runs.**~~ Answered: regisseur is its own service on the host
   ([regisseur.md](design/regisseur.md#scope)).
4. ~~**Ticket format.**~~ Answered: a Markdown file with front matter in the work repo, checked
   against `ticket.json`, each change of state a commit
   ([regisseur.md](design/regisseur.md#tickets)).
5. **One host or many.** Designed in [pool.md](design/pool.md): one owner's machines are a pool,
   with slots per host, and instances run on it. Not built: everything runs on the host.
6. **The web app's stack.** Settled in [web-app.md](design/web-app.md): a Rust binary on hyper,
   a React front end embedded in it, and a viewer socket in each tool for live updates.
7. ~~**regisseur's workflow engine.**~~ Answered: our own, a reconcile loop with rules as
   configuration ([regisseur.md](design/regisseur.md#why-not-a-workflow-engine)). The question
   was: our own, or built on Temporal. Temporal gives durable,
   long-running workflows (restarts, retries, timers, waiting on people), which the work lifecycle
   needs. Against it: rules are configuration here and Temporal workflows are code, so regisseur
   would interpret the rules; ticket state must stay in the work repo, with Temporal holding only
   where each workflow has got to; it's a server and a database to run on the host; and its Rust
   support needs checking. *Before* rules stay in mime either way: they sit on the message's path.
   To try at step 7 of the build order, with the four example rules above.
8. ~~**Budgets.**~~ Answered: each role has a budget of turns, tokens and minutes per turn, and a
   ticket that spends it ends `blocked` ([regisseur.md](design/regisseur.md#budgets)). The question
   was: nothing limits an agent's tokens, turns or hours yet, so an agent stuck in a loop
   spends the model account until someone notices. The runner or regisseur needs a limit per task,
   set by role; barre's log already counts requests to the model's name, which can check it.
   Needed before agents start without a human watching (step 7).
9. **Waiting costs a running VM.** Answered, and built: parking ([parking.md](design/parking.md))
   stops the VM keeping its disk, and wakes it when a message comes; an agent lives on its disk
   between turns, so no snapshot is needed.
10. ~~**How many agents at once.**~~ Answered: `max_agents` in the instance, counting every agent,
    the lead included, and a queue for tickets waiting for a slot
    ([regisseur.md](design/regisseur.md#budgets)). The question was: the host's memory and CPUs set
    a limit, and 512 MiB per VM is
    already tight for Claude Code. regisseur needs a concurrency limit, and a queue for tickets
    waiting for a slot.
11. **Injection through content.** Channels decide which types may flow, not what a message or a
    ticket says. Another agent's message, a ticket, or a file in a repo can try to talk an agent
    into misusing its own access, within its rules. That's contained by what doesn't depend on the
    agent: its egress rules, credentials scoped to its repos, and merges kept for the human
    (principles 1, 8). Channels limit who can reach an agent, not what it can be told.
12. **More than one human.** The design has one `human` endpoint. A team needs to know whose answer
    a message is and who may approve what (principle 8). Not needed now; `human` shouldn't be
    assumed to be one person in what we build.
