# machinesdancing

**Don't prompt compliance. Enforce it.**

Run a team of AI coding agents on your own hardware, each in its own sandbox, and stay the one
who decides what ships.

![The live view: agents taking turns, the egress gateway refusing a site, and what needs you](docs/images/graph.png)

> **An open experiment in AI security.** Can the rules of an AI team be enforced by
> infrastructure, instead of written in a prompt and hoped for? This is our answer so far: run
> every day on the project's own host, where agents build machinesdancing itself, with its
> [known limits](#known-limits) stated. Not hardened and not audited yet: review, criticism and
> attacks on the design are welcome ([SECURITY.md](SECURITY.md)).

## The problem

Coding agents today run **as you**: your SSH keys, your git credentials, your API keys, all your
files, your network. The rules ("never push to main", "don't touch prod", "ask first") are **a
prompt**, which can be misread, forgotten, or talked out of by a web page or an issue. And every
permission prompt is a human watching panes.

**Here, the prompt holds the task; the system holds the rules.** What an agent may reach, say and
change is enforced around it, by a hypervisor, a gateway and a message bus, not asked of it.

## What's different

There are many ways to run coding agents. Most fall into four kinds, and each leaves something out:

| | What it leaves out |
|---|---|
| **Agent CLIs on your laptop** | They run as you, with the rules in a prompt. One agent, no team. |
| **Cloud coding agents** | Your code and keys run on someone else's infrastructure, under their policy. |
| **Sandboxes** | They contain one agent's code. No team, no channels, no lifecycle, no human authority. |
| **Multi-agent frameworks** | The team's shape is code in the same process as the agents: its rules hold only as long as the agents and the framework keep them. |

machinesdancing is the combination: **the shape of a team, declared as configuration, and
enforced by infrastructure the agents can't reach.** An org chart for AI agents, enforced like a
firewall.

You design the team. The template has two roles, a lead you talk with and workers that deliver
pull requests, but roles are yours to name and shape. Each part of their shape is held by a
different tool:

| You decide | Enforced by |
|---|---|
| **Who is on the team:** the roles, each agent in its own µVM with its own budget of turns and tokens | jete, the VM manager, and regisseur, the control plane |
| **What each role may reach:** the sites, by name, and the credentials added on the way | barre, the egress gateway |
| **Who may say what to whom:** the channels between roles and you, each message type a JSON Schema | mime, the message bus |
| **What each role may change:** the repos, through a GitHub App per role with only the permissions it needs | GitHub, through the Apps and the repos' rules |
| **What only you decide:** queuing work, merging, releasing | regisseur (agents only propose drafts), and the repos' rules |

## Who it's for

People and companies that want AI agents as **infrastructure**: running unattended on servers they
own, several at once, under a policy they can read, review and audit. Think of running your own CI
runners, but for agents.

It isn't a laptop tool. Setting it up takes a Linux server with KVM, an hour, and a GitHub App per
role. For one agent at your desk, an agent CLI is the simpler choice.

## Your agents, on your hardware, under your rules

AI sovereignty, starting with everything around the model:

- **On your machines.** Each agent runs in its own Firecracker µVM on hardware you own: a real
  kernel boundary, not a container. It can install, build and break anything inside, and nothing
  outside. Idle agents are parked and give their memory back.
- **Never holding your keys.** A µVM holds no secret: no model token, no GitHub token, only
  placeholders. The egress gateway adds the real credentials on the way out, so there is nothing
  in the VM to steal.
- **Reaching only what you allow.** Every connection leaves through the gateway, which allows
  sites by name, per role. Everything else is refused, logged and shown to you.
- **Every message on your record.** Agents, you and the control plane talk over a message bus with
  declared channels and schemas. Who may say what to whom is configuration; anything else is
  refused with a reason and recorded, on your host.
- **Merging and releasing stay human.** Agents act on GitHub as Apps with only the access their
  role needs; repository rules keep merging and release tags yours.

Today the agents think with Claude, through Anthropic's API: the one thing that still leaves your
premises. Models served on your own hardware are planned
([pool.md](docs/design/pool.md#local-models-later)).

## What you do

You write a ticket. An agent picks it up in a fresh µVM, clones your repo, works on a branch and
opens a pull request. When the choice is yours, it asks, and waits. You review and merge; it
can't.

| | |
|---|---|
| ![The ticket board: what's waiting for you, drafts an agent proposed, tickets at work](docs/images/tickets.png) | ![A ticket: the task, the agent's question waiting for an answer, its timeline](docs/images/question.png) |
| **Tickets.** What waits for you first: a question, a pull request to review. Below, drafts agents proposed for you to queue, and the work in flight with its budget. | **A question.** An agent stops and asks when the choice is yours. You answer in the page, and it carries on. |

The pictures use made-up data.

## The whole boundary, in one file

Your team's setup is a repo of your own. Its `instance.toml` is the boundary: what each role may
reach, and who may say what to whom. It names credentials; it never holds them.

```toml
[roles.worker]
github_app = "myteam-worker"                     # a GitHub App; its key stays on the host
allow = ["api.anthropic.com@claude",             # @claude: a credential barre adds
         "github.com@github-git", "api.github.com@github-api",
         "index.crates.io", "static.crates.io"]  # and nothing else: NXDOMAIN

[[mime.channels]]                                # the worker may ask you, and you answer
from = "worker"
to = "human"
types = ["question", "reply"]

[[mime.channels]]
from = "human"
to = "worker"
types = ["answer", "note"]
# No channel between agents: anything not declared is refused, with a reason, and recorded.
```

Widening it is a commit you review, not a sentence the agent reads.

## It builds itself

Of the **170 pull requests** merged into this repo so far, **84 were opened by worker agents**,
each from its own µVM, and reviewed and merged by a human (December 2026).

## Where it's going

- **A pool of hosts.** Several machines as one capacity for agents, so a team isn't limited to one
  server.
- **Several teams on one platform.** Instances side by side, each with its own roles, repos and
  boundary.
- **More agent programs.** OpenCode next to Claude Code, by a small adapter.
- **Models on your own hardware.** Roles that think with a model served by one of your hosts.

The detail, step by step, is in [docs/build-order.md](docs/build-order.md).

## How it fits together

Small tools, each with one job, named from ballet:

| Tool | | What it does |
|---|---|---|
| **jete** | *jeté*: a leap | Boots jailed Firecracker µVMs from a guest image built on your host; runs commands in them over vsock. |
| **barre** | the rail dancers hold | The egress gateway: each VM reaches only the sites its role allows, by name; adds credentials; logs it all. |
| **mime** | the gestures dancers talk with | The message bus: typed messages over declared channels, checked against a schema, all recorded. |
| **regisseur** | *régisseur*: runs the show | The control plane: tickets in git, roles, rules, budgets; starts an agent per ticket, parks and wakes them. |
| **webapp** | the loge, the box seat | The page you watch and answer from: a live graph, the tickets, a replay. |

```mermaid
flowchart LR
    human([You])
    subgraph host[Your host]
        view[webapp<br/>your view]
        cp[regisseur<br/>tickets, rules, budgets]
        bus[mime<br/>channels, schemas, record]
        jete[jete<br/>µVM manager]
        gw[barre<br/>allowlist, credentials, log]
        subgraph vm1[µVM: worker]
            a1[agent + mime CLI]
        end
        subgraph vm2[µVM: lead]
            a2[agent + mime CLI]
        end
    end
    subgraph outside[Outside]
        direction TB
        model[(Model API)]
        repos[(Your repos)]
    end
    human -- watches, writes tickets, answers --> view
    human -- reviews, merges --> repos
    view --> cp & bus
    cp -- create, exec, remove --> jete
    jete -- boots --> vm1 & vm2
    bus <--> cp
    a1 & a2 -- vsock --> bus
    a1 & a2 -- all network --> gw
    gw --> model & repos
```

Each µVM has exactly two ways out, both ending at a host tool that checks them.
[docs/architecture.md](docs/architecture.md) has the whole picture, and
[PRINCIPLES.md](PRINCIPLES.md) the principles every design follows.

## Try it

You need a Linux machine with KVM (x86_64, Ubuntu Server 26.04 tested; 16 GB runs three agents)
and a machine to run Ansible from. [The getting-started guide](docs/guides/getting-started.md) goes
from a bare machine to a merged pull request, in about an hour, most of it waiting for the first
build:

1. **Install the host** from a release with one Ansible playbook.
2. **Run the smoke test:** a µVM boots, the gateway allows one site and refuses another, messages
   go both ways.
3. **Make your instance:** your team's setup, and a GitHub App per role.
4. **Queue a ticket** in the web app, and review the pull request that comes back.

Agents run [Claude Code](docs/guides/claude-code.md) on your Claude subscription or API key.

## Known limits

A prototype, not hardened and not audited. [The security model](docs/security-model.md) has the
whole picture: the attacker, each boundary and where it is in the code, how each claim was tested,
and everything below in detail.

- **Shared hosting.** Where barre doesn't decrypt, it checks the name in the TLS handshake and
  passes the bytes: a client can name an allowed site and ask the same CDN for another (domain
  fronting).
- **Other ports aren't inspected.** A name allowed on a port can carry anything on that port.
- **Injection through content.** Channels decide who can reach an agent, not what it can be told.
  That is contained by egress, scoped credentials and your merge, not prevented.
- **One host, one human.** More of either is designed for, not built.

## Learn more

| | |
|---|---|
| [Getting started](docs/guides/getting-started.md) | From a bare machine to a ticket done by an agent. |
| [The web app](docs/guides/web-app.md) | Using it day to day. |
| [Running regisseur](docs/guides/regisseur.md) | Tickets, budgets, parking, what to do when something's wrong. |
| [Claude Code in a µVM](docs/guides/claude-code.md) | Running Claude Code behind barre, on its own or under regisseur. |
| [Development](docs/guides/development.md) | Building from source, testing, releasing. |
| [Designs](docs/design/) | One per tool ([jete](docs/design/jete.md), [barre](docs/design/barre.md), [mime](docs/design/mime.md), [regisseur](docs/design/regisseur.md)), and [instances](docs/design/instances.md), [repo access](docs/design/repo-access.md), [the pool of hosts](docs/design/pool.md). |
| [Build order](docs/build-order.md) | What's built, and what comes next. |
| [Talks](docs/talks/) | Slides from talks about the project. |

## Security

To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[Apache License 2.0](LICENSE). Copyright 2026 Carlos Westman.
