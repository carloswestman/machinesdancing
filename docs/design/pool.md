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
| Hosts | Any Linux machine with KVM that the owner adds: Ubuntu Server, configured by the same Ansible roles, in the `vm_hosts` group. | Nothing about a host is special; the host is the first. |
| Shared hosts | A host may run other things too. It gives the pool a **memory budget** for agents, and slots come from that budget. | The second machine also serves a local model (llama.cpp on a Radeon MI50): agents get what it doesn't use. |
| Slots | Per host: its budget divided by the VM size (`barre_vm_mem_mib`), kept by the host's jete (`max_vms`, in `/etc/jete/jete.toml`), which refuses a VM past it (exit code 75; regisseur waits). The pool's capacity is the sum. An instance may cap what it uses (`max_agents`). | Memory is what limits a host. |
| Placement | regisseur places a new agent on the host with the most free slots. An agent stays on its host: parked, it wakes there, since its disk is there. | Simple, and parking keeps disks local. |
| Instances | One regisseur per instance (`regisseur@<instance>`, as instances.md designs), each placing its agents on the pool. | An instance's bug, crash or reload leaves the others alone. |
| The bus | **One mime per instance**, next to its regisseur, and a **relay** on every host. Agents reach their host's relay over vsock, as they reach mime today; the relay forwards each VM's messages over the tailnet to the mime of the instance that placed it. | Messages are few (a handful a turn), so a hop costs nothing. One bus per instance keeps one record and one order of its conversation (principle 9), one inbox per agent wherever its VM runs, and its own `human` and `system`; instances share no process that holds their messages ([instances.md](instances.md#two-instances-on-one-host)). |
| Egress | **One barre per host.** Its rules come from regisseur; its log is merged by the web app, and later kept in one durable record. | barre is on the path of every request and sits on each VM's own link; a central one would tunnel every VM's traffic across the tailnet and stop all hosts' egress if it failed. |
| The web app | One app, on one host, that reads every host's tools and shows the pool as one: one Graph, one Activity, the slots of every host. With several instances, an instance picker. | The human watches one place. |

## What runs where

| | Per host | Once |
|---|---|---|
| jete | ✓, with a daemon on a Unix socket, reached from regisseur's host through SSH (jete's M3, [jete.md](jete.md#m3-second-part-the-daemon)) | |
| barre | ✓, with the policies and credentials of the VMs on that host | |
| mime | the relay: the host's VMs' vsock listeners, forwarding to each VM's instance's mime | one per instance: channels, schemas, inboxes, the record, the viewer socket |
| regisseur | | one per instance, on any host |
| web app | | one |
| Instance and work repos | | on GitHub, as now |

**Credentials**: regisseur holds each instance's credentials and gives a host's barre those of the
VMs it starts there, as it does on one host now. When the VM is removed they go with it.

**Who is speaking**: today mime takes a sender from its socket, so an agent can't speak as another
(principle 7). Through a relay, mime takes the sender from the relay's word, and trusts a host's
relay only for the VMs regisseur placed on that host: a relay naming a VM of another host is refused,
and recorded. Relays reach mime over the tailnet with the host's identity, and nothing else may.

**The record**: each instance's mime record is that instance's, in one order, wherever its agents run. barre's logs are per
host: the web app merges them with mime's and regisseur's by time, and a durable record of every
host's egress is the next step for barre ([build-order.md](../build-order.md#known-gaps)).

**Talking between hosts**: only over the tailnet, and only from the tools: jete's daemon (through
SSH), the mime relays, barre's viewer socket, regisseur's. Agents still reach nothing but their own host's relay
and barre.

## Adding a host

1. Install Ubuntu Server, join the tailnet, add the host to the Ansible inventory with its agents'
   memory budget (`pool_memory_mib`).
2. Run the playbooks: jete, barre, the mime relay and the guest image.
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
| P1 | A second host | The second machine is in the pool with its budget. A ticket queued while the host's slots are full runs on it: its VM is there (`jete ls` there), its messages reach the human and `system` through its host's relay, a relay speaking for a VM it doesn't host is refused, its pull request is reviewed and merged as any other, and the web app shows it with the rest. Parking and waking work on it. |
| P2 | Two instances on the pool | Two instances, each with its regisseur, place agents on both hosts; the web app's picker shows each; neither sees the other's tickets, messages or credentials. |

## Open questions

1. **Where regisseur, mime and the web app run** when their host is down: they're one process each,
   on one host, and every host's agents depend on them (an agent's message waits until mime is
   back). Moving them is a reinstall for now.
2. **Placement beyond free slots**: a role that needs the GPU host's model nearby, or a repo whose
   cache disk is on one host. Not until something needs it.
3. **The GPU host's budget** while the model runs: how much of its 32 GB llama.cpp needs at the
   model's context size, measured before the budget is set.
