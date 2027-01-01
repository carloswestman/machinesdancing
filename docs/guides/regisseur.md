# Running tickets with regisseur

regisseur turns a ticket you commit into an agent that works on it, and takes it through to your
merge ([regisseur.md](../design/regisseur.md)). You write tickets, answer questions, review and
merge. regisseur does the rest: it boots a µVM, gives the agent its task over mime, checks its
pull request, and removes the µVM when the work is merged or stopped.

## What you need

Everything [claude-code.md](claude-code.md) needs for working on a repo and talking over mime:
barre and mime on the host, a guest image with Claude Code and mime, and an instance. Start the
instance from the template: `scripts/new-instance DIR` copies `templates/instance/` (a lead and a
worker, their channels, budgets, parking, message types, an example skill and a README), asks for your
GitHub owner, the repos the roles work on and the work repo, and makes a git repo of it. The template
passes `regisseur check` as it is, and a test keeps it so. Then, once:

1. **The Claude token on the host.** regisseur starts agents on the host, so the token has to be
   there: `scripts/install-claude-token --instance NAME` copies it from the Mac, over ssh's stdin, to
   `/etc/machinesdancing/credentials/NAME/claude/token`, root only (each instance has its own). regisseur never reads it:
   `agent-credentials` gives it to barre for each VM.
   **A credential the host holds** (the key of a model server, say: not minted, the same for every VM
   whose rules use it). Pipe its header line to `scripts/install-credential INSTANCE NAME [--host H]`
   (`MD_HOST` if no `--host`), e.g. `read -rs h && printf '%s\n' "$h" | scripts/install-credential example llm-key --host HOST`
   (typed at the prompt, so the value is in no file or history; `printf` is a shell builtin, so it is in no `ps`).
   It must be one line, `Name: value`; it goes over ssh's stdin to
   `/etc/machinesdancing/credentials/INSTANCE/static/NAME` (root, 0600) and is never printed or logged.
   `NAME` is lowercase letters, digits and `-`, and not `claude`, `github-git` or `github-api`. A role's
   rule `host@NAME` then uses it: regisseur passes the name to `agent-credentials --static` when it
   starts or wakes a VM, and never reads the value. `regisseur check` (on the host) and the running
   instance warn of a rule whose credential isn't installed; an agent started on a host that lacks it
   isn't started, and its ticket is blocked with `credential NAME isn't installed`.
2. **A work repo**, private, for the tickets: `tickets/<id>.md`, one file each.
3. **regisseur's App.** Its own GitHub identity, so its commits are its own
   ([why](../design/regisseur.md#its-github-app)):

   ```bash
   scripts/create-github-app example-regisseur --permissions contents=write,pull_requests=write
   scripts/install-github-app example-regisseur
   ```

   Install it on the work repo, the instance repo and the repos the roles work on. Its tokens are
   narrowed per repo: write on the work repo, read elsewhere. (To post the lead's reviews from the
   web app, add *Pull requests: Read and write* to it later: see `post_reviews`, below.)
4. **The instance.** `scripts/new-instance` made it, with the `[regisseur]` section (the work repo,
   regisseur's App, `max_agents`) and the channels with `system` already in it; the template's
   README says what each file is and what to change first. `task`, `ready-for-review`, `not-ready`,
   `propose-ticket`, `propose-review` and `proposed` are regisseur's own types: name them in
   channels, don't define them ([instances.md](../design/instances.md#format) describes each
   piece). Check it with `regisseur check` ([development.md](development.md#running-regisseur)),
   then push it: regisseur reads it from GitHub, not from your Mac.
5. **Apply `site.yml`**, for `github-token --read` and `agent-credentials`, then install regisseur:

   ```bash
   MD_INSTANCE=~/path/to/instance scripts/install-regisseur
   ```

   Later updates go with everything else through `scripts/deploy`
   ([development.md](development.md#everyday-commands)).

## A ticket

Commit a file to the work repo's `tickets/`, named for the ticket:

```markdown
---
title: "README: mention mime"
state: queued
---

The README doesn't mention mime, the message bus (docs/design/mime.md). Add it.
```

`repo` and `role` are optional when the instance has one of each. Within a minute, regisseur picks
it up: it boots a µVM, clones the repo on the branch `ticket/<id>`, sends the agent its `task`,
and commits `state: in-flight`, with the agent's µVM. From then on it commits each change of state
itself. Write `state: draft` for a ticket that shouldn't start yet.

You can also write tickets from the [web app](web-app.md), once it has the form: regisseur
commits the file for you, as a `draft` or `queued`. Over its viewer socket, regisseur takes `write`
(a new ticket, or an edit of a `draft`), `queue` (a `draft` becomes `queued`) and `discard` (a
`draft` is deleted). It refuses an id used before (even by a ticket since deleted), a repo or role
the instance doesn't have, and a text over 64 KiB, saying why. `regisseur stop` stays on the
command line and the control socket; these three aren't there.

## While it works

The [web app](web-app.md) shows all of this in a browser, and lets you answer and stop from it. The
shell does the same:

```bash
ssh "$MD_HOST" sudo regisseur ls          # tickets, their agents, questions waiting for you
ssh "$MD_HOST" sudo regisseur ls --finished 10   # and the 10 most recently finished, newest first
ssh "$MD_HOST" sudo regisseur follow      # events as they happen
ssh "$MD_HOST" sudo mime inbox            # questions, as JSON
ssh "$MD_HOST" "sudo mime send answer --to ID <<<'{\"text\": \"...\"}'"
```

When the agent's pull request is open, it sends `ready-for-review` to `system`. regisseur checks
that the pull request is from the ticket's branch, opened by the role's App, with the commit the
agent named at its head. Then the ticket is `review`. If not, the agent gets `not-ready`, with why.

Review and merge on GitHub, as usual. Within a minute of the merge, the ticket is `done` and the
µVM is gone, with its access. Closing the pull request without merging cancels the ticket.

With the rules on (below), a review asking for changes, or commenting, reaches the agent within a
minute: the ticket goes back to `in-flight`, and the agent reads your review with `gh`, pushes a
fix and sends `ready-for-review` again. When `main` moves, regisseur merges it into the branches
of tickets in review; on a conflict, the agent is told, with the files, and resolves it.

## Scheduled tickets

Work that recurs (a daily check, a weekly dependency update) can be written by regisseur on a
timer, from a template in the work repo ([design](../design/schedules.md)). Everything after the
ticket is written is as for any ticket: its role, budget, room, pull request and your merge.

1. **Add the schedule** from the **Recurring** section of the web app's Tickets tab (**New
   schedule**), or by hand as a file `schedules/quality-check.md` in the work repo, beside `tickets/`.
   Its front matter is the template's fields (`title`, and `repo` and `role` as for any ticket; no
   `state` of the ticket) and the timing; its body is the template's text. `{date}` in the title or
   the text becomes the run's date (`2027-01-04`):

   ```markdown
   ---
   title: "Quality check {date}"
   role: worker
   repo: OWNER/REPO
   cron: "0 7 * * 1-5"                    # five fields: minute hour day month weekday
   tz: Europe/Paris                       # an IANA zone; default UTC
   state: queued                          # the runs' state: or draft, and you queue each run
   followed_by: lead                      # optional: the running lead of this role follows each run
   paused: false                          # true: no runs, and no skips recorded
   ---

   Measure the pipeline's output against the samples in `samples/`, and fix the worst case you
   find. Name the sample, and what you ran, in the pull request.

   If every sample passes, open no pull request: send `nothing-to-do` saying what you checked.
   ```

   The name is the file's, and starts each run's id. It is checked as you save it (and by
   `regisseur check --work DIR`): a cron that isn't five fields or doesn't parse, an unknown `tz`, a
   role or repo the instance doesn't have, a name that isn't lowercase letters, digits and dashes, a
   `state` other than `queued` or `draft`, and a `followed_by` that isn't a role that delivers
   messages. A file that doesn't pass (edited by hand) makes no runs and is shown with its error on
   the board, as a broken ticket is. `[[schedules]]` in `instance.toml` is not read: `regisseur check`
   warns if it is there.

2. **Let the worker send `nothing-to-do`**: a channel from the worker to `system` carrying it
   (the example instance has one), so a check that finds nothing ends the ticket without a pull
   request.

The Recurring section lists each schedule with when it runs in words and its next run; its page has
**Edit**, **Pause** or **Resume**, and **Delete**, and lists the tickets it made, newest first, with
why each finished. Each change is a commit by regisseur in the work repo; an edit on GitHub works too.
A new or resumed schedule, or one whose cron or zone you changed, starts from now: a time that has
passed doesn't run. A changed template applies from the next run. Deleting a schedule stops it; its
tickets stay.

Then, each minute or so, regisseur looks at each schedule. The latest time that's due and not yet
dealt with makes a ticket `quality-check-20270104-0700` (the schedule's zone), with
`origin: schedule:quality-check`:

- A run is **skipped while an earlier ticket of the schedule is open** (not `done` or `cancelled`,
  a draft included): yesterday's pull request still in review means no second one today.
- After **downtime**, only the latest missed time runs; the older ones are skipped.
- A schedule regisseur sees for the first time (or resumed, or with a new cron or zone) starts from now: the times before it aren't run.
- What ran is kept in regisseur's own state, so a draft you discarded isn't made again.
- Each run, and each skip with its reason, is an event (`schedule.ran`, `schedule.skipped`;
  `regisseur follow`).

With `followed_by`, when a run's agent starts, the running lead of that role becomes its follower
(as **Follow with** does), and gets the "in review" and "done" notices. With no such lead running, the
run goes ahead unfollowed. When a worker ends a scheduled ticket with `nothing-to-do`, the ticket is
`done` with the reason "nothing to do: ..." and the VM is removed; on any other ticket the message is
refused, and the worker is told why. To stop a schedule, pause it (or delete it).

## Rules

Reactions beyond the lifecycle are rules, in the instance, each with its channel:

```toml
[[regisseur.rules]]
on = "review.submitted"
do = "send-review"

[[regisseur.rules]]
on = "main.updated"
do = "update-branches"

[[regisseur.rules]]
on = "ticket.state"                 # a ticket someone proposed changed state
do = "notify-proposer"              # `progress` to that agent, if it's still running

[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready", "review", "conflict"]
```

`notify-proposer` tells an agent what became of a ticket it proposed
([lead.md](../design/lead.md#part-3-the-lead)): when the ticket is queued, in review (with its pull
request), done, blocked, cancelled, or a draft discarded, the agent still running gets a `progress`
from `system`, a sentence with the ticket's file and pull request in `refs`. It needs a channel
`system → ROLE` carrying `progress` for each role that can propose, and the instance doesn't load
without it. `progress` is regisseur's own type, with a required `text`.

## Message types and their schemas

Each message type's schema is the one place its fields are described. regisseur's own types
(`task`, `ready-for-review`, `note`, ...) live in `crates/regisseur/types/`; the instance's own
(none are needed to start) are the files named in its `[mime.types]`. **Every field needs a `description`**:
agents read it, with `mime types TYPE` and in the error of a refused message, and the worker
preamble's list of `ready-for-review`'s fields is generated from it. `regisseur check` warns, naming
the type, the field and the file, for each field of a type a channel carries that has none; it's a
warning, so an instance without descriptions yet still loads. A test makes it an error for
regisseur's own types.

The web app renders each message from its type's schema (`GET /api/types`): a top-level
`"x-headline": "FIELD"` names the field the message leads with, and `"x-hide": true` on a field
leaves it out where the conversation already shows it. `regisseur check` warns for a type a channel
carries with no `x-headline`, or one naming a field the type doesn't have.

## When the configuration changes

regisseur reads the instance from GitHub every minute, and a deploy restarts it. A change reaches an
agent at the moments below, not at once:

| What | Reaches an agent |
|---|---|
| Its channels and the schemas of its types (mime) | When it starts or wakes from parking |
| Where it may connect (barre's rules) | When its VM starts: at spawn, or when it wakes |
| Its budget | When its runner starts: at spawn, or when regisseur restarts |
| The parking policy, the queue, `max_agents` | At once, on the next pass |
| Its instructions and the task | At its first turn only |
| Skills | At spawn only: copied in, and a woken agent keeps the ones it started with |

So after changing the instance, or deploying a change to a message type:

- **Workers** pick it up at their next wake. With parking on, that's after their next quiet spell.
- **The lead** has no parking policy, so it keeps what it started with: stop it, and the next one
  starts with the new configuration.
- **To revoke access at once,** such as a channel or a site you've removed, stop the tickets of the
  agents that had it. Until it restarts, an agent keeps what it was given.

## What a role is told

An agent's first prompt is three parts: the role's **instructions**, the **contract**, then the task message.

Give a role instructions in `instance.toml` with a path in the instance repo; it's optional:

```toml
[roles.lead]
delivers = "messages"
instructions = "roles/lead.md"
```

The file is Markdown with placeholders, replaced when the agent is spawned. There's no other syntax: no conditionals, no loops.

| Placeholder | For | Value |
|---|---|---|
| `{role}`, `{ticket}`, `{workspace}` | every role | the role's name, the ticket's id, the agent's workspace |
| `{repo}`, `{branch}` | `delivers = "pull-request"` | OWNER/REPO and the ticket's branch |
| `{clones}`, `{work}` | `delivers = "messages"` | the read-only clones (paths, comma-separated) and the work repo |

A role with no `instructions` gets its lifecycle's default (`crates/regisseur/roles/pull-request.md` or `messages.md`): short and generic, with no team practice. Say how your team works in your own file.

The contract is generated and always added after the instructions, whatever they say: regisseur's code relies on it. It holds the lifecycle's own sentences (what the role delivers, how its ticket ends) and one sentence for each protocol type the role has a channel for (`ready-for-review` with its fields from the schema, `note`, `propose-ticket`, `review`, `conflict`, `progress`, and so on). A type with no channel for the role isn't mentioned, so adding or removing a channel changes what the agent is told.

`regisseur check` reports an instructions file that doesn't exist (or leaves the instance repo) and a placeholder the role's lifecycle doesn't fill, as errors. A type named in backticks in the file, such as `` `propose-review` ``, that the role can neither send nor receive is a warning: the file was probably written for a channel that's gone.

## Skills

A skill is a folder `skills/NAME/` in the instance repo with a `SKILL.md` (front matter `name`, the same as the folder, and `description`) and any files beside it. Give a role its skills in `instance.toml`; it's optional:

```toml
[roles.lead]
skills = ["reviewing-a-pull-request", "seeing-a-page"]
```

Names are lowercase letters, digits and dashes. Every role also gets regisseur's tool skill, `mime` (how to use the bus), which comes with regisseur (`crates/regisseur/skills/mime/SKILL.md`) and isn't named in `skills`. The guest image carries no skills.

regisseur copies the tool skill and the role's skill folders into the directory the harness reads them from (`skills` in `harnesses/claude-code.toml`: `/home/agent/.claude/skills`), owned by the harness's user, after the clone and before the first turn. It happens at spawn only: a parked agent keeps its disk, so a woken agent has the skills it started with, and a changed skill reaches the next agent spawned. A folder of the same name already there (from an older image) is replaced.

`regisseur check` reports as errors a skill named but missing, a `SKILL.md` without `name` and `description`, a `name` that isn't its folder's, and a name that isn't lowercase letters, digits and dashes. It warns when a role's skills total more than 1 MB, since they're copied at every spawn.

## A role on a local model

A role can run on a model a pool host serves instead of Claude: its harness is `opencode`, it names
the model, and its rules name the model's endpoint, with no Anthropic name. The owner has declared the
endpoint in barre (`barre_endpoints` in the Ansible inventory) and installed its key with
`scripts/install-credential` ([held credentials](../design/local-models.md#2-a-credential-the-host-holds-built)).
An example, with placeholders only:

```toml
[roles.worker-local]
harness = "opencode"
model = "MODEL-AS-THE-SERVER-NAMES-IT"
github_app = "example-worker"
delivers = "pull-request"
allow = ["ENDPOINT.endpoint.internal@CREDENTIAL", "github.com@github-git", "api.github.com@github-api"]

[[repos]]
url = "https://github.com/OWNER/REPO"
roles = ["worker", "worker-local"]

# The same channels as a worker's, for the role: system -> worker-local (task, not-ready, review),
# worker-local -> system (ready-for-review), worker-local -> human (question).
```

A ticket picks it with `role: worker-local`. What to know:

- `model` is required when the harness's adapter uses `{model}` (`opencode` does) and refused when
  it doesn't (`claude-code`): `regisseur check` says which. Its characters are letters, digits and
  `. _ : / @ + -`.
- The role's rules must name exactly one endpoint (`NAME.endpoint.internal@CREDENTIAL`): the adapter's
  configuration file points at `https://NAME.endpoint.internal/v1`. The credential is the one the
  owner installed; a host without it doesn't start the agent, with the reason on the ticket.
- At spawn regisseur writes OpenCode's configuration in the VM
  (`/home/agent/.config/opencode/opencode.json`, mode 0600): the provider, a placeholder key (barre
  sets the real one), the model, and a limit of 60 model calls a turn. At spawn only, like skills: to
  change the model, end the ticket's agent and start another.
- OpenCode reads the role's skills from the same directory as Claude Code (`~/.claude/skills`).
- `regisseur check` doesn't look the endpoint up on the host's barre (`barre endpoints` is readable
  by root and the `barre` group only, and regisseur has no sudo line for it); an undeclared endpoint
  shows up at spawn or in barre's log as a name that doesn't resolve.
- Every host that runs such a role needs a guest image built with OpenCode in it: rebuild the image
  (`scripts/build-rootfs`) after this change.

## A lead

A role with `delivers = "messages"` is a lead: an agent the human talks with, that proposes tickets
([lead.md](../design/lead.md#part-3-the-lead), and its [role and channels](../design/instances.md#the-lead)
to paste into the instance). Until the web app has its Lead tab, you start one by writing a ticket
in the New ticket form (or a file in the work repo) with `role: lead`, and queue it; its text is
the first message. It gets a µVM, one of the slots, and read-only clones of the repos its role
lists in `~/repos/OWNER/REPO`, on their default branch. There's no branch and no pull request: it
isn't nudged for ending a turn, and the ticket stays `in-flight`, the lead waiting for its next
message, until you stop it (**Stop this ticket**, or `regisseur stop ID`).

- **One at a time.** A second lead ticket stays `queued`, and `regisseur ls` says `waits for
  lead-1: one lead ticket runs at a time`; it starts when the first ends.
- **Its budget** is the role's `[roles.lead.budget]` over the ticket's life, as a worker's. Spent,
  the ticket is `blocked` and mime refuses a note, saying why.
- **What it proposes** is a draft with `origin: lead:<vm>`, under the role's `drafts` cap. A lead
  can't propose another lead ticket.
- **Talk to it** with notes: `sudo mime send note --as human --to VM <<<'{"text": "..."}'`, and
  answer its questions as for any agent.
- **It reviews** the pull requests of the tickets it proposed, when `notify-proposer` tells it they're
  in review: it checks the branch out in its read-only clone, runs what the ticket's done-when
  names, looks at a web change at 1280 and 390 wide, and sends you `propose-review` (the web app
  shows it on the ticket with a button that copies it and opens the pull request). It never posts
  on GitHub. Needs `propose-review` in the instance's `lead → human` types.

### The lead's GitHub App

The lead only reads, so its App is read-only, and separate from the worker's. On the Mac:

```bash
scripts/create-github-app example-lead --permissions contents=read,pull_requests=read
scripts/install-github-app example-lead
```

Install it on **every repo the lead's role lists** and on **the work repo** (it reads the tickets
there), and nothing else. Grant exactly: *Contents: read* and *Pull requests: read* (GitHub adds
*Metadata: read*). No write permission of any kind, no administration, no `workflows`. Name it as
the role's `github_app`. For each lead, regisseur has `agent-credentials --read` mint one token
narrowed to those repos (they must have one owner), read only, and barre sets it on the VM's
requests to `github.com` and `api.github.com`; it never holds the key. Apply `site.yml` again after
updating the repo: `github-token` and `agent-credentials` take several repos for this.

## Notes to an agent

The human can say something to a running ticket's agent without being asked
([lead.md](../design/lead.md#part-2-saying-something-to-an-agent)): a `note`, which the agent
answers with a `reply` and then carries on. They're regisseur's own types, so the instance only
declares their channels; add these to its `instance.toml`:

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

From the host: `sudo mime send note --as human --to VM <<<'{"text": "Use the old API."}'`, then
`sudo mime log --from VM` for the reply. A note is delivered between turns, as an answer is. An
agent in review is woken by it: the ticket is `in-flight` for that turn, and goes back to `review`
when it ends with nothing pushed. A note costs a turn, against the ticket's budget; once the budget
is spent mime refuses it, and says why.

## Stopping one

- `state: cancelled` in the ticket, `ssh "$MD_HOST" sudo regisseur stop ID`, or **Stop this ticket**
  in the [web app](web-app.md#stopping-a-ticket): its agent is removed.
- A ticket regisseur `blocked` says why in `reason`: a budget spent, turns failing, a VM gone. The
  µVM is kept, so you can look (`sudo jete exec ID -- ...`). Set `state: queued` to start a fresh
  agent on the same branch, or `cancelled` to end it.

You may set `draft`, `queued` and `cancelled`. Any other change you make to `state`, regisseur puts
back, and says why in its commit.

## Budgets

Each role has limits, in the instance, so an agent stuck in a loop stops by itself:

```toml
[roles.worker.budget]
turns = 30            # over the ticket's life
turn_minutes = 60     # a longer turn is stopped
tokens = 5_000_000    # input, output and cache writes, as Claude Code reports them
```

`max_agents` is how many µVMs regisseur keeps running at once, blocked ones included. Parked ones
([below](#parking)) don't count. Queued tickets wait for a slot, oldest first, after any agent
waiting to be woken.

`post_reviews = true` in `[regisseur]` (default off) turns on **Post** in the web app: the lead's
proposed review is posted on GitHub as regisseur's App, after your click
([why](../design/lead-assists.md#3-posting-a-review-through-regisseur)). regisseur's App needs
**Pull requests: Read and write**, which the `--permissions` above gives it. An App made before
this with `pull_requests=read` gets it on GitHub: the App's settings, *Permissions & events*, then
accept the change on each installation. With the setting off, read is enough. `regisseur check` says whether it is on.

## Parking

An agent that has nothing to do can have its VM stopped, keeping its disk, and woken by the next
message ([design/parking.md](../design/parking.md)). It's **off by default**: nothing is parked
unless the role says when, in the instance:

```toml
[roles.worker.parking]
review = "10m"       # the ticket is in review, and the agent is between turns
question = "30m"     # the agent is waiting for an answer

[roles.lead.parking]
in-flight = "30m"    # the ticket is in flight, and the agent is between turns
```

- The keys are the system's own words: a ticket state (`in-flight`, `review`) or `question`.
  Anything else is refused by `regisseur check`. A key left out isn't parked.
- Durations are `30s`, `10m` or `1h`.
- The rule is the same for each key: the agent is **between turns**, in that state, for that long,
  counted from when its last turn ended, or it was woken. A turn in progress is never stopped.
- A parked agent shows `parked` in `regisseur ls`, with when and why (`parked_reason`: the key, or
  `making-room`, or `host-restart`). The slot line counts it out: `slots` has `used` (running) and
  `parked`.
- **Waking never depends on the policy.** A message for a parked agent (a review, an answer, a
  note) wakes it when a slot is free; removing the policy leaves already-parked agents waking on
  their next message. With no slot free, it stays parked and the message waits, and wakes go
  before queued tickets.
- If every slot is held by a running agent and a wake waits, regisseur parks one early: the one
  idle longest that is between turns and whose role has a policy, unless it was woken in the last
  10 minutes. If none qualifies, the wake waits for a slot.
- A wake that fails (the VM, its credentials or its mime attachment) is tried again after 2 s and
  10 s, then every 5 minutes, without end: nothing is given up, and it wakes once the cause is
  fixed, with its messages, session and disk. After the third failure the agent is shown as
  `wake_failing` in `regisseur ls` (since when, and the last error), with the event
  `agent.wake-failing`, and it no longer holds a slot back from queued tickets. A wake that then
  succeeds says `failing_since` in `agent.woken`. A wake that keeps failing means a host problem
  (barre down, the disk full): fix that, and it wakes on its own.
- Below 10 GB free on `/var/lib/vms` nothing is parked: the event `parking.skipped` says why.
- **After a reboot**, every agent whose VM is stopped is woken, whatever the policy: mime forgets
  its attachments at a reboot, and a stopped VM can't be attached again, so a parked agent would
  be unreachable. Each is woken the normal way (slot-limited, before the queue), with
  `parked_reason` `host-restart` until then, and one whose turn was cut short is told so. With the
  policy on, an agent that is idle again is parked again. A parked agent parked since the host
  booted is left alone by a regisseur restart.
- A ticket that is done or cancelled removes its parked VM.
- **A removal on a host that can't be asked** (the ticket is done or cancelled, its host is down)
  waits: the VM and its agent stay, and one `agent.remove-waiting` event (`vm`, `ticket`, `host`) says
  so, not one per pass. When the host answers, the removal runs with the usual events. It is kept in
  memory only: a restarted regisseur removes it on its first pass.
- **Main moves while an agent in review is parked**: it's woken for it (`agent.woken` says `for:
  "main moved"`), its branch is brought up to main, and it's parked again at once if nothing came
  of it, without spending a turn. A conflict sends it `conflict`, as for a running agent, and it
  takes a turn. This wake waits for a free slot; it never parks another agent to make room.

## A restart in the middle of a turn

A turn is for the messages it was started with. Regisseur keeps them in the agent's saved state
(`turn_messages`) until the turn ends, and a turn that ends normally clears them. If regisseur
restarts (or is stopped) while a turn runs, that turn is redone: the prompt says it was cut short
and that it was for these messages, gives them as usual, and carries the preamble when the agent
has no session yet. The agent is told to check what it already did (git status, git log, the pull
request). The redone turn is the same turn, counted once; its start is said with `turn.started`
and `redo: true`, and the ticket's Timeline shows the first try cut short and the turn redone. A
later turn resumes its session (`--resume`); a first turn, which has no session to
resume, starts a new one with the preamble and the task. Nothing is sent to mime again. An agent
parked by `host-restart` wakes first, then redoes the turn. (`claude -p --session-id` would let
regisseur pick the session up front, but a session that was never written can't be resumed and
one that was can't be started again under the same id, so regisseur doesn't use it.)

## When something's wrong

- **The same error every pass** (a step that keeps failing) is said once in 10 minutes, in the
  record and the journal, and again at once if the error changes.

- `regisseur ls` shows a ticket it can't read as `invalid`, with why: fix the file. The reason is
  the schema's (`crates/regisseur/types/ticket.json`): the field and what's wrong with it, such as
  `state: "started" is not one of [...]`, or the name of a field it doesn't know (a typo, or one of
  the names kept for later).
- `journalctl -u regisseur -o cat` has every event and error.
- barre's log says what an agent reached, or was refused ([claude-code.md](claude-code.md#seeing-what-it-did)).
- An answer the agent seems not to have had: `sudo mime log --to ID` shows whether mime accepted
  it, and `regisseur ls` whether the agent is still waiting.
- `its budget of N turns is spent` / `its budget of N tokens is spent (M used)`: it hit its
  [budget](#budgets). See what it did; raise the budget if it was getting somewhere, then `state:
  queued`.
- `a turn ran longer than N minutes, and was stopped`: one turn went past `turn_minutes`. See what
  it was stuck on, or raise the limit, then `state: queued`.
- `two turns in a row failed; the last: ...`: the harness errored twice, and the rest is its error.
  Fix that (often a credential), then `state: queued`.
- `it ended its turn twice without asking a question or sending ready-for-review`: it stopped, even
  after a `not-ready`. Read its work, make the ticket clearer, then `state: queued`.
- `its VM is gone` / `its agent is gone`: the µVM or its state vanished, say in a reboot. `state:
  queued` starts afresh on the branch, which keeps what was pushed.
- `its VM didn't start: ...`: jete couldn't boot it, and the rest says why. Fix the host, then
  `state: queued`.
- `its agent couldn't be set up: ...`: attaching, credentials, the clone or sending the task failed;
  the rest says which. Fix that, then `state: queued`.
- `role R's allow rules give no credential C (NAME@C)`: the role lacks a rule its harness or GitHub
  needs. Add it to the instance, then `state: queued`.
- `the instance has no role R`, `the instance has several roles: say which, with role`, `role R
  doesn't work on REPO`, `role R works on no repo`, `role R works on several repos: say which, with
  repo`: the ticket's `role` or `repo` doesn't pick one. Fix them in the ticket, then `state:
  queued`.
