# The pool — design

The **pool** is the machines that run agents, as one capacity. **Instances** run on it. A host is
capacity; an instance is trust (its repos, roles, credentials and record,
[instances.md](instances.md)). This is designed, not built: the step after
[parking](parking.md) in [build-order.md](../build-order.md#designed-not-built). It answers
architecture's question 5, one host or many ([architecture.md](../architecture.md#open-questions)),
and replaces the "two instances on one host" part of instances.md.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| One owner | A pool belongs to one owner, and only that owner's instances run on it. | A host holds the credentials of every agent it runs, while it runs it. Within one owner that's fine; an instance with another owner (a client, a company) gets a pool of its own. |
| Hosts | Any Linux machine with KVM that the owner adds: Ubuntu Server, configured by the same Ansible roles, in the `vm_hosts` group. | Nothing about a host is special; hemlock is the first. |
| Shared hosts | A host may run other things too. It gives the pool a **memory budget** for agents, and slots come from that budget. | The second machine also serves a local model (llama.cpp on a Radeon MI50): agents get what it doesn't use. |
| Slots | Per host: its budget divided by the VM size (`barre_vm_mem_mib`). The pool's capacity is the sum. An instance may cap what it uses (`max_agents`). | Memory is what limits a host. |
| Placement | regisseur places a new agent on the host with the most free slots. An agent stays on its host: parked, it wakes there, since its disk is there. | Simple, and parking keeps disks local. |
| Instances | One regisseur per instance (`regisseur@<instance>`, as instances.md designs), each placing its agents on the pool. | An instance's bug, crash or reload leaves the others alone. |
| The bus | mime runs on every host. Agents reach it over vsock, which is local to a host. regisseur and the web app connect to every host's mime over the tailnet. | vsock doesn't cross machines; the tools already talk over sockets. |
| The web app | One app, on one host, that reads every host's tools and shows the pool as one: one Graph, one Activity, the slots of every host. With several instances, an instance picker. | The human watches one place. |

## What runs where

| | Per host | Once |
|---|---|---|
| jete | ✓, with a daemon that takes requests over the tailnet (jete's M3, [jete.md](jete.md#milestones)) | |
| barre | ✓, with the policies and credentials of the VMs on that host | |
| mime | ✓, with the inboxes and the record of the VMs on that host | |
| regisseur | | one per instance, on any host |
| web app | | one |
| Instance and work repos | | on GitHub, as now |

**Credentials**: regisseur holds each instance's credentials and gives a host's barre those of the
VMs it starts there, as it does on one host now. When the VM is removed they go with it.

**The record**: each host's mime records the messages of its VMs. The web app merges them by time,
as it already merges regisseur's events, mime's lines and barre's. A message between an agent and
`system` or `human` is recorded on the agent's host.

**Talking between hosts**: only over the tailnet, and only from the tools: the daemon's API, mime's
and barre's sockets, regisseur's. Agents still reach nothing but their own host's mime and barre.

## Adding a host

1. Install Ubuntu Server, join the tailnet, add the host to the Ansible inventory with its agents'
   memory budget (`pool_memory_mib`).
2. Run the playbooks: jete, barre, mime and the guest image, as on hemlock.
3. regisseur and the web app pick the host up from the pool's configuration; its slots appear in
   the slot line.

## Local models, later

A host can serve a model to agents: the second machine runs llama.cpp's server (Qwen) on its GPU.
Two things are needed, neither of them now:

- **A harness that speaks its API.** Claude Code talks only to Anthropic's; OpenCode (the first
  adapter planned beyond Claude Code) can use an OpenAI-compatible server. A role then names its
  harness and model.
- **A narrow barre rule for a private address.** barre refuses names that resolve to private
  addresses, on purpose. Reaching a model on the tailnet takes an explicit rule for one address and
  port, for the roles that use it.

## Milestones

| | Goal | Done when |
|---|---|---|
| P1 | A second host | The second machine is in the pool with its budget. A ticket queued while hemlock's slots are full runs on it: its VM is there (`jete ls` there), its messages reach the human and `system`, its pull request is reviewed and merged as any other, and the web app shows it with the rest. Parking and waking work on it. |
| P2 | Two instances on the pool | Two instances, each with its regisseur, place agents on both hosts; the web app's picker shows each; neither sees the other's tickets, messages or credentials. |

## Open questions

1. **Where regisseur and the web app run** when hemlock is down: they're one process each, on one
   host. Moving them is a reinstall for now.
2. **Placement beyond free slots**: a role that needs the GPU host's model nearby, or a repo whose
   cache disk is on one host. Not until something needs it.
3. **The GPU host's budget** while the model runs: how much of its 32 GB llama.cpp needs at the
   model's context size, measured before the budget is set.
