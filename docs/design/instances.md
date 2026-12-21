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
- `roles.<name>.github_app` names the GitHub App the role acts as.
- `repos` lists the repos the instance works on, and which roles may work on each.

For mime ([mime.md](mime.md#endpoints-and-channels)), the message types, each a JSON Schema file
in the instance, and the channels between roles, `human` and `system`:

```toml
[mime]
wait_after = ["question"]            # optional; claude-vm waits for an answer after these

[mime.types]
question = "mime/question.json"
answer = "mime/answer.json"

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
`ready-for-review`, `propose-ticket`, `propose-review`, `proposed`, and `note` and `reply` above): they're named in channels, never in `[mime.types]`. `claude-vm` leaves
channels with `system` out, since nothing answers there without regisseur.

```toml
[regisseur]
work = "https://github.com/example-org/example-work"
github_app = "example-regisseur"
max_agents = 2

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
| Credentials | Per instance | On the host, under `/etc/machinesdancing/credentials/<instance>/`, the Claude token too |
| regisseur | Per instance | One process each (below) |
| jete, barre, mime | Shared | One of each per host |
| Slots | Shared | The host's, in its configuration (below) |
| Web app | Shared | One app, an instance picker, and an "All" view |

What keeps instances apart is credentials and egress, not where their files are: an agent of one
instance gets no credential of another, and no barre rule to reach its repos. The repos decide
who may change those rules.

### Two instances on one host

> Superseded by [pool.md](pool.md): hosts form one owner's pool, with slots per host, and
> instances run on the pool. What follows still holds for one host: regisseur once per instance,
> mime and the viewer sockets carrying the instance.

Instances share a host when it has the memory for both. Its services:

- **jete and barre** work per VM and read no instance: each VM gets its rules and credentials when
  it boots. They serve every instance as they are.
- **mime** is configured per VM too, so an agent reaches only its own channels. But `human` and
  `system` are one endpoint each on the bus, and its record and viewer socket hold every
  instance's messages. Endpoints and messages carry their instance, and the viewer socket is
  read per instance.
- **regisseur** runs once per instance, as a systemd template (`regisseur@<instance>`), each with
  its own App, configuration (`/etc/regisseur/<instance>.toml`), state
  (`/var/lib/regisseur/<instance>`) and socket (`/run/regisseur/<instance>`). One instance's bug,
  crash, rule or reload leaves the other alone, and none of them needs to know about the others.
- **The web app** connects to each regisseur's socket, and its instance picker chooses between
  them.

Slots are the host's memory, not an instance's budget, so `max_agents` moves from
`[regisseur]` in the instance to the host's configuration. Every instance draws from one pool:
each regisseur takes a slot before it boots a VM and gives it back when the VM is removed, through
a lock per slot in `/run/machinesdancing/slots`. An instance can set a cap of its own below the
host's, so one busy instance can't take every slot:

```toml
# The host's configuration, from Ansible
[slots]
total = 6

# instance.toml
[regisseur]
max_agents = 4                       # optional: this instance's cap, at most the host's
```

With one instance on a host, nothing changes but where `total` is set.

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
