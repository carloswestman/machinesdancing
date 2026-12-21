# machinesdancing

A harness for running a team of AI agents as a governed system, built from small, independent
tools.

> **Status: experimental.** A work in progress, built in the open; not for production. What
> works today and what comes next is tracked in [docs/build-order.md](docs/build-order.md). Built
> and tested so far: jete (Firecracker µVMs), barre (egress by name), mime (the agent message bus),
> Claude Code running in a µVM behind barre, and regisseur, the control plane, which has taken a
> ticket to merge unattended on the host (milestone R1).

## What you need

A Linux machine with KVM (x86_64, tested on Ubuntu Server 26.04, 16 GB of memory runs three
agents) with `sudo` and SSH, and a machine to run Ansible from. The full table (CPU, memory, disk,
network, accounts) is in the
[getting-started guide](docs/guides/getting-started.md#requirements).

| Start here | |
|---|---|
| [PRINCIPLES.md](PRINCIPLES.md) | Vision and principles. Every design decision must comply with them. |
| [docs/architecture.md](docs/architecture.md) | The big picture: the tools, how they connect, where things are stored. |
| [docs/build-order.md](docs/build-order.md) | What we build next, in what order, and where each step stands. |
| [docs/design/jete.md](docs/design/jete.md) | Design of jete, the first tool: a fast Firecracker VM manager. |
| [docs/design/barre.md](docs/design/barre.md) | Design of barre, the egress gateway: what VMs may reach, by name. |
| [docs/design/mime.md](docs/design/mime.md) | Design of mime, the message bus: every message between agents, the system and the human, over declared channels with schemas. |
| [docs/design/regisseur.md](docs/design/regisseur.md) | Design of regisseur, the control plane: it starts agents on tickets and moves work through rules. |
| [docs/design/instances.md](docs/design/instances.md) | Design of instances: one team's setup, kept outside this repo. |
| [docs/design/repo-access.md](docs/design/repo-access.md) | Design of repo access: agents use git as developers, as a GitHub App per role. |
| [docs/guides/development.md](docs/guides/development.md) | Setting up the Mac, and how building and testing work. |
| [docs/guides/claude-code.md](docs/guides/claude-code.md) | Running Claude Code in a VM behind barre, on your Claude subscription. |
| [docs/guides/regisseur.md](docs/guides/regisseur.md) | Running regisseur. |
| [docs/guides/web-app.md](docs/guides/web-app.md) | Using the web app day to day. |
| [ansible/](ansible/) | Installs machinesdancing on a host you run, from an inventory kept outside this repo. |

## Try it

[The getting-started guide](docs/guides/getting-started.md) takes you from a bare Ubuntu machine
to a ticket done by an agent: install the host from a release, run the smoke test, make an
instance and queue a ticket. To build and change the tools yourself, see
[development.md](docs/guides/development.md); running Claude Code in a µVM behind barre, with
nothing else, is in [claude-code.md](docs/guides/claude-code.md).

## Security

To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[Apache License 2.0](LICENSE). Copyright 2026 Carlos Westman.
