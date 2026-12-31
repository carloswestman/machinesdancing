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

## P1 in detail: a second host

What the first step needs, now that each instance has its own regisseur and mime on one host
([instances.md](instances.md#two-instances-on-one-host)) and the host's slots are jete's. One host
stays the **home host**: it runs every regisseur, every instance's mime and the web app, as now.
Other hosts run only what is per host: jete, barre, a mime relay and the guest image.

### regisseur reaches a host the way it reaches its own

regisseur already runs every tool through a prefix (`Host.sudo`, `/usr/bin/sudo -n`) and the
sudoers lines its role writes. A remote host is the same `Host` with another prefix:
`ssh -T regisseur@<host> sudo -n`, so every call it makes today (`barre-vm run|start|stop|rm`,
`jete ls --json`, `jete exec`, `mime attach`) runs on that host unchanged.

| Part | Decision | Why |
|---|---|---|
| The hosts | regisseur's configuration lists them: `[[hosts]]` with `name`, and `ssh` (absent for the home host). Ansible writes it from the inventory's `vm_hosts`, for every instance's regisseur. | One list, from the place that already knows the hosts. |
| The transport | SSH, as user `regisseur` on each host, with a key that lives only on the home host. Each host's `authorized_keys` accepts that key for that user only, and its host key is pinned in the home host's `known_hosts` by Ansible (no trust on first use). | SSH is already how the owner reaches every host, its identities are files Ansible manages, and a remote `sudo` keeps the sudoers lines as the one list of what regisseur may do. |
| What it may do there | The same sudoers lines as on the home host, written by the same role on every host, for every instance on the pool. | One definition. A host runs any instance's agents. |
| A dead link | A call that fails because SSH can't connect (exit 255) is "the host is unreachable": the host's free slots count as 0, its agents keep their state, and the call is retried as a call to a down host is today. One event when a host goes unreachable, one when it comes back. The loop never waits on a host: one task per host looks (`jete ls`) and sends the result to the loop, no call about a VM is made while its host is unreachable, and viewer and control requests are answered at once, from the state as it is. | A host going away mustn't block the rest, or wrongly end agents that may still be running. |
| Connections | One multiplexed SSH connection per host (`ControlMaster`, `ControlPersist`), kept open by regisseur. | A turn makes several calls. A new handshake each time would add a second to each. |

### Slots and placement

- regisseur asks each host's jete for `max_vms` and `running` (`jete ls --json`), as it asks its own now,
  and reports them as `slots.hosts` in `ls`, one entry per host with its name. The web app's chip
  already sums that list.
- A new agent goes to the reachable host with the most free slots, under the instance's own cap
  (`max_agents`). A tie goes to the home host. A refusal from jete (exit 75) moves on to the next
  host before the ticket waits.
- An agent stays on its host for its life. regisseur records the host with the agent, and parked, it
  wakes there, since its disk is there. A host that is unreachable when a wake is due leaves the agent
  parked, with "host unreachable" as its wake failure.

### Credentials stay on the home host

`agent-credentials` today reads the long-lived keys on the host it runs on. On a remote host that
would mean copying every instance's App keys to every host. Instead:

- It runs on the home host, mints what a VM needs there (the GitHub tokens, which last an hour), and
  hands each value to the VM's host through the same SSH link, on standard input:
  `barre credential VM NAME` runs there and reads the value from stdin, as it does now.
- The Claude token is the exception: it is long-lived, and the VM's host's barre must hold it while
  the VM runs. It reaches that host the same way, only into `/run/barre/credentials`, and goes when the
  VM goes. It never sits in `/etc` on a remote host. (barre has always kept every credential in `/run`;
  `barre credential-serve`, the forced command of the `agent-credentials` user there, writes the same
  files as `barre credential`.)
- The long-lived App keys stay in `/etc/machinesdancing/credentials` on the home host only.

So a remote host holds the credentials of the VMs it runs, while they run, and nothing more: the
promise in "Credentials" above, now with the mechanism.

### The mime relay

An agent reaches mime over vsock: its VM's vsock connections arrive on a Unix socket in its jail, which
`mime attach` binds and hands to the mime service. On a remote host there is no mime service. There:

- **`mime relay`** runs on every host other than the home host, as user `mime`. `mime attach`, run there
  by regisseur, binds the VM's socket as now and hands it to the relay instead of a local service.
- **The relay's link to the instance's mime** is SSH too: for each instance with VMs on the host, the
  relay keeps one connection to the home host as a dedicated user, `mime-relay`, whose
  `authorized_keys` line forces one command, `mime relay-serve --instance NAME --host HOST`, and allows
  no shell, no forwarding and no other command. The forced command names the host, so mime knows which
  host is speaking from sshd's own authentication, not from anything the relay says. Each host has its
  own key.
- **Over that link**, the relay forwards each VM's lines, tagged with the VM, and carries mime's answers
  back. Same protocol, one more field. Messages are few, so one connection per instance per host is plenty.
- **Who is speaking:** mime accepts a line from host H for VM V only if regisseur attached V on H
  (`mime attach` from regisseur now names the host). Anything else is refused and recorded, as the
  decisions table says.
- **When the link drops,** the relay reconnects. A VM's send waits or fails as it would if mime were
  restarting: the agent retries, as it does now.
- The home host's VMs keep reaching their mime directly. A relay there would add a hop and change a
  path that works.

### barre, the images and the web app

- **barre** runs on every host, as now. `barre-vm` there loads the VM's policy. Its record is that host's.
- **The guest image** is built on each host (`scripts/build-rootfs` with `MD_HOST`), with the same pins.
  The manifest says which image a VM booted, so two hosts' images can be compared.
- **The web app** reads each remote host's barre viewer through a Unix socket whose forwarder unit (user
  `barre-remote`, on the home host) runs ssh as user `webapp` there, with a
  forced-command key (`barre viewer-proxy`, read-only, the viewer socket's own operations). It merges
  them into egress, the stream and metrics, each line tagged with its host. The Dashboard's Agents card
  gains a line per host (used of max, reachable or not). A forwarder instance that fails (ssh exit 255, as
  through a cut link) is collected at once (`CollectMode=inactive-or-failed`; its error stays in the journal),
  and the role removes the socket and service of a host no longer listed (stopped, disabled, files deleted).

### What adding a host takes

1. Ubuntu Server, on the tailnet, in the inventory's `vm_hosts` with `pool_memory_mib`.
2. The site playbook. It installs jete, barre, the relay, the `regisseur`, `mime` and `webapp` users with
   their `authorized_keys`, and the sudoers. On the home host, it adds the remote host's key to
   `known_hosts` and the relay's key to `mime-relay`'s `authorized_keys`.
3. `scripts/build-rootfs` for the host.
4. `scripts/deploy`, which restarts the regisseurs with the new host in their `[[hosts]]`.

### Tickets, in order

Each leaves the pool working with whatever hosts it has; with one host, nothing changes.

1. **pool-hosts** ✓: `[[hosts]]` in regisseur's configuration, a `Host` per entry (the home host only, until
   2), the agent's host recorded, `slots.hosts` in `ls`, placement by free slots, and an unreachable host
   counted as 0. Tests with two fake hosts.
2. **pool-ssh** ✓: the SSH transport. The `regisseur` key and users, the pinned host keys, `ControlMaster`,
   exit 255 as unreachable, and the same sudoers on every host. `agent-credentials` splits into minting on
   the home host and `barre credential` on the VM's host. A test against a second `sshd` on the same machine.
3. **mime-relay** (done): `mime relay` and `mime relay-serve`, the `mime-relay` user with its forced command,
   attach naming the host, and the refusal of a line for a VM on another host. Tests with two hosts' relays
   faked on one machine.
4. **webapp-pool** ✓: each host's barre viewer through a socket per host (a forwarder's ssh to `barre viewer-proxy`, the `webapp` user there), lines tagged
   with their host (`pool_host`), per-host lines on the Dashboard.
5. **pool-drill**: the second host joins.
   - A ticket runs there while the home host is full.
   - Its messages go through its relay, and a relay speaking for another host's VM is refused.
   - It parks and wakes there.
   - Its egress shows in the web app.
   - Taking the second host off the tailnet makes its slots 0 and its agents "host unreachable", and the
     rest carry on.

## Local models, later

Notes toward the design, and the spike that starts it: [local-models.md](local-models.md).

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
| P0 ✓ | Two instances on one host | Built ([instances.md](instances.md#two-instances-on-one-host)): one regisseur and one mime per instance, the host's slots kept by jete, one web app with a picker, and a drill that checks the separation. |
| P1 ✓ | A second host | The second machine is in the pool with its budget. A ticket queued while the host's slots are full runs on it: its VM is there (`jete ls` there), its messages reach the human and `system` through its host's relay, a relay speaking for a VM it doesn't host is refused, its pull request is reviewed and merged as any other, and the web app shows it with the rest. Parking and waking work on it. Done 26 December 2026 ([build-order.md](../build-order.md), step 13). |
| P2 ✓ | Two instances on the pool | Two instances, each with its regisseur, place agents on both hosts; the web app's picker shows each; neither sees the other's tickets, messages or credentials. Done 26 December 2026: an agent of each instance placed on the second host by free slots and running there at once; a `mime send` from each to the other's VM refused through that host's relays ("no recipient"), in both directions; each VM with its own instance's policy and GitHub credential; `drill-instances`'s isolation and web checks passing. |

## Open questions

1. **Where regisseur, mime and the web app run** when their host is down: they're one process each,
   on one host, and every host's agents depend on them (an agent's message waits until mime is
   back). Moving them is a reinstall for now.
2. **Placement beyond free slots**: a role that needs the GPU host's model nearby, or a repo whose
   cache disk is on one host. Not until something needs it.
3. **The GPU host's budget** while the model runs: how much of its 32 GB llama.cpp needs at the
   model's context size, measured before the budget is set.
