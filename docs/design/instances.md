# Instances — design

An **instance** is one team's setup of machinesdancing: the repos its agents work on, the roles
they take, what each role may reach and do, and which credentials it uses, by name. The tools in
this repo are generic and open source; an instance is everything that makes them one team's
harness. It's the *instance config* store of [architecture.md](../architecture.md#where-things-are-stored).

## Scope

**Holds**

- The instance's repos, and which role works on each.
- Roles: what an agent in each role may reach (barre rules) and which credentials it uses.
- Channels and message schemas, for mime.
- The work repo, rules, harnesses and budgets, for regisseur ([regisseur.md](regisseur.md#configuration)).
- Later: each role's instructions and the skills it's given ([instructions.md](instructions.md)).

**Does not hold**

- Secrets. It names credentials; their values live on the host (see [Credentials](#credentials)).
- Anything about the tools themselves: how jete, barre or the scripts work is this repo's.

## Decisions

| Topic | Decision |
|---|---|
| Never in this repo | No instance is committed here, not even the one that works on machinesdancing itself. This repo says nothing about any team's setup (principle 4). |
| A repo of its own | An instance is a git repo, usually private. Its changes are reviewed like code (principle 15). A plain directory works too, for trying things out. |
| Found by path | The tools find the instance through `MD_INSTANCE`, the path of a checkout. Today the scripts on the Mac read it; when regisseur runs on the host, the host has its own checkout. |
| One file to start | `instance.toml` at the instance's root. It grows a section per step: roles and repos for repo access, channels with mime, rules with regisseur. |
| Many instances | Nothing in the tools assumes there is only one. Each instance has its own repos, its own GitHub identities and its own credentials. See [Several instances](#several-instances). |

## Format

**The starting point is a template**, `templates/instance/` in this repo: a complete instance with a
lead and a worker, which `scripts/new-instance DIR` copies into a new repo. A test loads it with
the checks of `regisseur check`, so it stays valid as the format changes. The sections below
describe the parts it is made of.

What step 4 ([repo-access.md](repo-access.md)) needs, and no more:

```toml
# instance.toml
name = "example"

[roles.worker]
github_app = "example-worker"        # a credential name, not a value
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api"]   # barre rules

[[repos]]
url = "https://github.com/example-org/example"
roles = ["worker"]
```

- `roles.<name>.allow` is a list of barre rules, in barre's syntax (`name[:ports][@credential]`):
  `@credential` names a credential barre sets on that name's requests, which the host supplies.
- A role is checked when the instance loads (`regisseur check` reports every problem, not the
  first): its `allow` must give the credentials it needs (`@claude` for the claude-code harness;
  `@github-git` and `@github-api` for a role that delivers a pull request), and its name can't be
  `human`, `system` or `barre`, which are mime's own parties.
- The platform's types, with their fields and who reads each, are in
  [message-types.md](message-types.md), generated from the schemas.
- `question`, `answer` and `progress` are platform types, like `note`: named in channels, with
  schemas fixed by regisseur (`text` required; `question` may also carry `options`). An instance
  that still defines one in `[mime.types]` loads, with a warning (from `regisseur check`, and one
  `instance.warning` event at load): "question is a platform type: its definition here is ignored;
  remove it from mime/types". The built-in schema is used. This is to become an error, in a later
  change, once the instance repos are clean.
- The web app takes roles as the instance has them: a role that delivers `messages` gets a panel in
  the Lead tab (the tab is hidden with none) and is drawn as a lead in the graph, tagged with its own
  name; the New ticket form offers the roles that deliver a pull request, with "any" only when there
  is exactly one.
- `roles.<name>.github_app` names the GitHub App the role acts as.
- `repos` lists the repos the instance works on, and which roles may work on each.

For mime ([mime.md](mime.md#endpoints-and-channels)), the message types, each a JSON Schema file
in the instance, and the channels between roles, `human` and `system`:

```toml
[mime]
wait_after = ["question"]            # optional; claude-vm waits for an answer after these

[mime.types]
# only the instance's own types; question, answer and progress are regisseur's

[[mime.channels]]
from = "worker"
to = "human"
types = ["question"]

[[mime.channels]]
from = "human"
to = "worker"
types = ["answer"]
```

`note` (human → role) and `reply` (role → human) are regisseur's too, for the human to say
something to a running agent unprompted, and for it to answer. An instance that wants them adds
only the channels, and doesn't define the types:

```toml
[[mime.channels]]
from = "human"
to = "worker"
types = ["note"]

[[mime.channels]]
from = "worker"
to = "human"
types = ["reply"]
```

`claude-vm` reads it: it attaches a VM to mime with the channels to and from its role, and the
schemas of the types they carry. Without a `[mime]` section, VMs aren't on the bus.

For regisseur ([regisseur.md](regisseur.md#configuration)), the work repo, regisseur's App, and
channels with `system`, which carry regisseur's own types (`task`, `not-ready`,
`ready-for-review`, `propose-ticket`, `propose-review`, `proposed`, and `note` and `reply` above), and those agents talk with the human in: `question`, `answer` and `progress`. They're named in channels, never in `[mime.types]`. `claude-vm` leaves
channels with `system` out, since nothing answers there without regisseur.

```toml
[regisseur]
work = "https://github.com/example-org/example-work"
github_app = "example-regisseur"
max_agents = 2
post_reviews = false                 # optional; true turns on Post for the lead's proposed reviews

[roles.worker.budget]                # optional; these are the defaults
turns = 30
turn_minutes = 60
tokens = 5_000_000

[roles.worker.parking]               # optional; without it nothing is parked
review = "10m"                       # keys: in-flight, review (ticket states) and question
question = "30m"                     # durations: 30s, 10m, 1h

[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready", "review", "conflict"]

[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review"]
```

To let a role propose tickets ([lead.md](lead.md#built-l3-part-1-an-agent-proposes-a-ticket)), add
`propose-ticket` next to `ready-for-review`, and `proposed` to the channel back (add to the types each
channel already carries; don't replace them: `review` and `conflict` are how reviews and merge
conflicts reach the worker), with the cap if the
default of 3 open drafts per VM isn't right:

```toml
[roles.worker]
drafts = 3                           # optional; open drafts per VM
color = "sage"                       # optional; the role's colour in the GUI: slate, sage, sand, rose, lilac or clay (default: from its name)

[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review", "propose-ticket"]

[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready", "review", "conflict", "proposed"]
```

### The lead

The lead ([lead.md](lead.md#part-3-the-lead)) is a role that delivers messages, not a pull request:
it talks with the human and proposes tickets. Its GitHub App is read-only
([the guide](../guides/regisseur.md#the-leads-github-app)). For the human to paste into the
instance (nothing of any instance is committed here); `question`, `answer` and `progress` are the
instance's own types, and `reply`, `note`, `propose-ticket`, `propose-review`, `proposed` and `task` are regisseur's:

```toml
[roles.lead]
harness = "claude-code"
delivers = "messages"
github_app = "example-lead"     # contents read, pull requests read
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api", "registry.npmjs.org:443", "static.crates.io:443"]
drafts = 20

[roles.lead.budget]
turns = 60
tokens = 10_000_000
turn_minutes = 60

[[mime.channels]]
from = "human"
to = "lead"
types = ["answer", "note"]

[[mime.channels]]
from = "lead"
to = "human"
types = ["question", "reply", "progress", "propose-review"]

[[mime.channels]]
from = "lead"
to = "system"
types = ["propose-ticket"]

[[mime.channels]]
from = "system"
to = "lead"
types = ["task", "proposed", "progress"]
```

**For an instance that has a lead already (L4):** the only change is `propose-review` in the types of
`lead → human`, as above (add to the line; don't replace the others), then push the instance and
rebuild the image (the skill, and fonts for screenshots, are in it). `regisseur check` accepts it.
Without it the lead's `propose-review` is refused by the bus and it says so.

and, to tell it what became of the tickets it proposed, the rule (any proposer may be told: it
needs `system → <role>: progress`, or the instance doesn't load):

```toml
[[regisseur.rules]]
on = "ticket.state"
do = "notify-proposer"
```

A role with `delivers = "messages"` needs `system → <role>: task`, or the instance doesn't load. Its
`[[repos]]` entries say which repos it gets read-only clones of; the work repo is read through
`gh`, so the App is installed there too.

The format is a starting point and will change as we build.

## Several instances

### What an instance is for

An instance is a trust boundary, not a project: one owner, one set of credentials, one set of
rules about what agents may reach, and one record of the work. One person's own projects share
all of those, so they're one instance, with several `[[repos]]`. Work for an organization is
another owner, with its own rules and its own people, so it's another instance.

Start a new instance when a project needs different trust:

- **Another owner.** The code belongs to an organization, a client, or someone you share it with.
  Their instance and work repos live in their account, next to the code, so access, review,
  retention and offboarding are theirs.
- **Other credentials.** Another model account, or GitHub identities that aren't the owner's.
- **Much wider reach.** A project whose agents need cloud APIs or production. Its barre rules
  would otherwise go to every other project's agents too.

Not for a new repo of the same owner: that's a `[[repos]]` entry.

### Projects inside one instance

- **Roles per repo.** A role's App can push to every repo it's installed on. Where an agent on one
  repo must not touch another, the repos get separate roles, or separate Apps installed on one
  repo each. Otherwise one role for all of them is fine.
- **Tickets name their repo.** The web app filters by repo, so several projects don't become one
  mixed list.
- **Slots are shared.** A busy project slows the others. A cap per repo, if it's ever needed, is
  smaller than a second instance.

### Where each part lives

| Part | Shared or per instance | Where |
|---|---|---|
| The tools | Shared | This repo |
| Instance config | Per instance | Its own repo, owned by whoever owns the code it governs |
| Work repo | Per instance | Next to its instance repo, same owner |
| GitHub Apps | Per instance | Registered by the instance's owner, installed only on its repos. GitHub allows 100 Apps per account or organization; an instance needs a few |
| Credentials | Per instance | On the host: the Claude token under `/etc/machinesdancing/credentials/<instance>/`; GitHub App keys under their instance-prefixed names |
| regisseur | Per instance | One process each (below) |
| jete, barre | Shared | One of each per host |
| mime | Per instance | One each, on the host (below) |
| Slots | Shared | The host's, kept by jete (below) |
| Web app | Shared | One app, an instance picker, and an "All" view |

What keeps instances apart is credentials and egress, not where their files are: an agent of one
instance gets no credential of another, and no barre rule to reach its repos. The repos decide
who may change those rules.

### Two instances on one host

The first step of the pool's P2 ([pool.md](pool.md#milestones)), on one host, before the second host
joins. Designed, not built.

**The rule: each instance gets its own process wherever a process holds its state, and shares a
process only where state is kept per VM.** Kept apart by the operating system, not by a filter in
the code: a bug in one instance's tools can't hand its messages or tickets to the other.

| Part | Shared or per instance | Why |
|---|---|---|
| jete | Shared | Per VM. Each regisseur already acts only on the VMs it recorded: `reconcile_vms` and `remove` loop over its own agents, and VM ids are random. |
| barre | Shared | Per VM, keyed by address: each VM's policy and credentials come with it and go with it. Its log holds every instance's VMs; the web app shows each instance its own. |
| mime | **Per instance**, `mime@<instance>` | It holds an instance's conversation: one `system` inbox that regisseur reads and acknowledges, one `human`, one record, one viewer socket. Shared, two regisseurs would acknowledge each other's messages, and the viewer would show and answer across instances. Each VM's listener is in its own jail, so two mimes don't collide: each attaches only its instance's VMs. |
| regisseur | Per instance, `regisseur@<instance>` | As before: one instance's crash, reload or rule leaves the other alone. |
| The web app | Shared, one app | It reads each instance's sockets, with an instance picker. |
| Slots | **The host's, kept by jete** | Below. |

This changes the pool's bus: one mime **per instance** for the pool, not one for every instance.
Each relay forwards a VM's messages to the mime of the instance that placed it.

**Slots.** *(Built: the first ticket, `host-slots`.)* Before it, each regisseur counts its own agents against its own `max_agents`, so two
instances could run twice the host's VMs. The host's count belongs to the host: jete knows every VM
running on it.
- `jete run` and `jete start` refuse when the host already runs its `max_vms`, which the Ansible role
  writes to `/etc/jete/jete.toml` when the host sets a budget (`pool_memory_mib`); unset, no limit. The daemon counts
  the running VMs and takes the slot in one step, so two requests can't both take the last one. The
  error is "the host runs its 3 VMs (max_vms)" and the exit code 75. Stopped VMs don't count.
- `jete ls --json` is an object: `max_vms`, `running` and `vms` (the list it used to print alone).
- regisseur takes a refusal as "no slot": the ticket waits, as it does at `max_agents` now, with one
  `ticket.waiting-for-host` event. It also reads the free slots from `jete ls --json` before trying,
  so the queue doesn't spin on refusals; the refusal is the guarantee. A refused wake waits too.
- An instance keeps `max_agents` as a cap of its own, so one busy instance can't take every slot.
- Stopped (parked) VMs don't count. Waking one takes a slot like booting one.
- This is the pool's model too: regisseur asks each host for its free slots.

**Names.** The instance's `name` in `instance.toml` is its key everywhere:
- `/etc/regisseur/<name>.toml`, `/var/lib/regisseur/<name>`, `/run/regisseur/<name>/`
- `/var/lib/mime/<name>`, `/run/mime/<name>/`
- `/etc/machinesdancing/credentials/<name>/claude/token`, so two instances can use two model accounts

GitHub Apps keep their flat names under `credentials/`: `new-instance` already prefixes them with the
instance's name.

**The commands on the host:**
- `regisseur` and `mime` take `--instance NAME`, which picks the sockets above. With one instance on
  the host it may be left out. *(Built: mime in ticket 2, regisseur in ticket 3. With several instances and no flag
  they refuse and name them; `MIME_SOCKET` and `REGISSEUR_SOCKET` still win.)* For regisseur it's `ls`, `show`,
  `stop` and `follow`.
- Each sudoers line names its instance's socket, not an environment variable, which `sudo` drops.
- `barre-vm rm` detaches the VM from the mime it was attached to.

**One regisseur user, for now.** Both regisseurs run as `regisseur`, so a bug in one could reach the
other's VMs through `sudo jete exec`. Same owner, same host, same tools: accepted for this step. A user
per instance, with jete's daemon checking which VMs a connection may touch, is the fix when an
instance with another owner needs it (pool.md: another owner gets a pool of its own anyway).

**Ansible's list.** `md_instances` is a list of the host's instances, each with `name` and, for
regisseur, `repo` and `github_app`. Unset, the one entry is built from `regisseur_instance` and
`regisseur_github_app`, with the name read from the checkout `MD_INSTANCE` names
(`scripts/instance-name`), so an existing inventory keeps working. A host with neither (jete, barre and mime, no instance yet) runs
`mime@default`, which moves to the instance's name once there is one. The `instances` role makes the list
(`md_instance_list`) for the mime, regisseur and webapp roles.

**Moving mime** *(built, ticket 2)*. The mime role stops and removes `mime.service`, moves what is in
`/var/lib/mime` into `/var/lib/mime/<name>/` (the first instance's, if there are several), clears the old
runtime files and starts `mime@<name>`; a second run moves nothing. The old unit's descriptor store,
with each VM's listening socket, went with it, so the new mime knows no VM. regisseur looks at
`mime ls` on every pass: a running agent is attached at once, and a parked one, whose VM is stopped and
can't be attached, is woken the usual way and parked again once it is. `barre-vm rm` asks every
`/run/mime/*/control.sock` to detach the VM; ids are unique, so one knows it.

**Moving the existing instance** *(built, ticket 3)*. The host's one instance today becomes
`regisseur@<its name>`. The regisseur role stops `regisseur.service`, moves the contents of
`/var/lib/regisseur` into `/var/lib/regisseur/<name>/`, `/etc/regisseur/config.toml` to
`/etc/regisseur/<name>.toml` and the Claude token to `credentials/<name>/claude/token` (the first
instance's, if there are several), removes the unit and starts `regisseur@<name>`; a second run moves
nothing. Running agents are cut short and redone, as on any restart; parked agents keep their
records, VMs and inboxes, and wake as before.

**One regisseur per instance** *(built, ticket 3)*. `regisseur@.service` runs `regisseur serve --config
/etc/regisseur/%i.toml --state /var/lib/regisseur/%i --run /run/regisseur/%i`, after `mime@%i` and
`jete`. The sudoers file has one App line per instance's regisseur App and each `mime` line names its
instance; the `jete` and `barre-vm` lines are shared. `agent-credentials` takes `--instance NAME` and
reads that instance's Claude token (`scripts/install-claude-token --instance NAME`). The web app reads
each instance's `viewer.sock`.

**The web app:**
- Its configuration lists instances (`[[instances]]`), each with its regisseur and mime sockets. barre's socket stays one.
- Every route that reads or sends takes the instance: `/api/i/<name>/tickets`, `/api/i/<name>/stream`
  and the rest. The picker chooses, and the URL keeps the choice.
- barre's log is filtered to the instance's VMs: those its regisseur lists and its event record of the
  last 30 days names. A line for a VM no instance has had (one booted by hand) shows in none.
- A ticket's thread is matched by the full URL of its work repo's ticket file, not by the ending
  `/tickets/<id>.md`, which two work repos can share.

**Tickets, in order.** Each leaves one instance working as before:

1. ~~**Host slots in jete.**~~ Done. `max_vms`, the refusal, regisseur's handling of it. After `jete-serve`.
2. ~~**mime per instance.**~~ Done. `mime@.service`, `--instance` on the client commands, regisseur and
   barre-vm passing the socket, the sudoers lines.
3. ~~**regisseur per instance.**~~ Done. `regisseur@.service`, `--instance`, per-instance paths and Claude
   token, Ansible's list of instances (`md_instances`, below), `install-regisseur` and `deploy` looping
   over it, and moving the existing instance. Ships with 2 in one deploy.
4. ~~**The web app per instance.**~~ Done. Config, routes, picker, filtered egress, thread matching
   ([web-app.md](web-app.md#the-api)). barre's lines show under an instance only for VMs that
   instance has had; a VM no instance has had (booted by hand) shows in none
   ([web-app.md](web-app.md#barres-lines-and-the-instances-vms)).
5. ~~**The drill.**~~ Done. A second instance on the host, from `scripts/new-instance` (the closing text
   for a second instance, a refused duplicate name, `--sample`), `deploy` and `install-regisseur` looping
   over `md_instances` (`scripts/md-instances`), `scripts/drill-instances`, and the guide
   ([getting-started.md](../guides/getting-started.md#a-second-instance-on-the-host)). The drill's results:
   [The record](#the-record).

**Done when** (the drill):
- Two instances run on one host, each with its regisseur and mime.
- A ticket in each runs to review at the same time.
- The host's slots hold across both: with `max_vms` 3 and three agents running, a fourth ticket in
  either instance waits.
- Neither sees the other's tickets, messages or egress in the web app, `regisseur ls` or
  `mime log`.
- An agent of one can't message the other's agents (mime refuses: no such VM).
- Each instance's agents use their own instance's Claude token.
- Restarting one regisseur leaves the other's agents running.

### The record

The drill, `scripts/drill-instances`, is run by the reviewer on the host after deploy, against a second
instance made by the guide, then the second instance is removed again by its steps. Its checks are the
"Done when" above, one each. Its result goes here:

| Date | Host | Result |
|---|---|---|
| 2026-12-24 | a live host, two instances, one agent running in each, no `--sample` (reviewer's run of the first version) | ok: units, separation, tokens (the two share one token, which the check says), restarts. slots not run (no samples). isolation and web failed for reasons in the drill, fixed since: its own refused message counted as a leak, and the web app's address was wrong. A run with samples is still to come. |

*Tokens.* barre's request lines don't name a credential, and barre doesn't know instances, so the drill
doesn't read them. It compares, on the host, barre's credential file for each running agent's VM with
its instance's token file, and prints neither value: that is the credential the agent's requests carry. It
says so when both instances share one token, since nothing then tells them apart.

## Credentials

The instance names credentials; the host holds their values.

- **Where:** files on the host under `/etc/machinesdancing/credentials/<name>/`, readable only by
  root. What the host mints from them goes to barre (`/run/barre/credentials`), never to the VM.
- **Who puts them there:** the human, from outside both repos. Neither this repo nor the instance
  holds a secret. The `credentials` Ansible role makes the directory; for a GitHub App,
  `scripts/install-github-app SLUG` copies the key from the Mac, over ssh's stdin.
- **Who reads them:** the host, when it starts an agent: it mints what the agent needs from them
  (for GitHub, a token that lasts an hour). The agent never sees the long-lived secret.

## Open questions

1. **Getting values onto the host.** By hand, or Ansible with a vault kept in the instance repo.
   the host is configured only through Ansible, which favours the vault.
2. **The instance on the host.** When regisseur reads the instance on the host, how its checkout is
   kept current: pulled on merge, or deployed like the rest of the host's configuration.
3. **Moving an instance.** Taking one to a host of its own: its credentials, its regisseur state
   and its part of mime's record have to move with it, and nothing of it stay behind.
4. **Slots of different sizes.** Every VM counts as one slot. Roles that need more memory, such as
   a company's Ruby and React builds, may need to count as more than one.
