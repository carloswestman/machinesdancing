# machinesdancing

Run a team of AI coding agents on your own machine, each in its own sandbox, and stay the one
who decides what ships.

You write a ticket. An agent picks it up in a fresh Firecracker µVM, clones your repo, works on a
branch and opens a pull request. When it's unsure, it asks you, and waits. You review and merge;
it can't. A web app shows all of it as it happens.

![The live view: agents taking turns, the egress gateway refusing a site, and what needs you](docs/images/graph.png)

> **Status: experimental.** Built in the open, and run every day on the project's own host, where
> agents build machinesdancing itself. Not for production yet. What works and what's next:
> [docs/build-order.md](docs/build-order.md).

## Why it's different

- **Each agent in its own µVM.** A real kernel boundary, not a container: an agent can install,
  build and break anything inside it, and nothing outside. Idle agents are parked and give their
  memory back.
- **Only the sites you name.** Every connection leaves through an egress gateway that allows sites
  by name, per role. GitHub and Anthropic, and whatever registries you add; everything else is
  refused and shown to you.
- **Every message on the record.** Agents, you and the control plane talk over a message bus with
  declared channels and schemas. Who may say what to whom is configuration, and nothing is said
  off the record.
- **Merging and releasing stay human.** Agents act on GitHub as Apps with only the access their
  role needs, and repository rules keep merging and release tags yours.
- **Small tools, each replaceable.** A VM manager, an egress gateway, a message bus, a control
  plane and a web app, each usable on its own. Your team's setup (roles, instructions, which
  repos) lives in your own repo, not in this one.

| | |
|---|---|
| ![The ticket board: what's waiting for you, drafts an agent proposed, tickets at work](docs/images/tickets.png) | ![A ticket: the task, the agent's question waiting for an answer, its timeline](docs/images/question.png) |
| **Tickets.** What waits for you first: a question, a pull request to review. Below, drafts agents proposed for you to queue, and the work in flight with its budget. | **A question.** An agent stops and asks when the choice is yours. You answer in the page, and it carries on. |

The pictures use made-up data.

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

## How it fits together

| Tool | What it does |
|---|---|
| **jete** | Starts and stops Firecracker µVMs from a guest image built on your host. |
| **barre** | The egress gateway: each VM reaches only the sites its role allows, by name. |
| **mime** | The message bus between agents, you and the control plane, over declared channels. |
| **regisseur** | The control plane: starts an agent per ticket, moves tickets through their states, parks and wakes agents. |
| **webapp** | The page you watch and answer from. |

[docs/architecture.md](docs/architecture.md) has the whole picture, and
[PRINCIPLES.md](PRINCIPLES.md) the principles every design follows.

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

## Security

To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[Apache License 2.0](LICENSE). Copyright 2026 Carlos Westman.
