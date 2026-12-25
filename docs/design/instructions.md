# What an agent is told — design

machinesdancing keeps **what the system enforces** apart from **what agents are told**.
barre enforces where a VM may connect, mime which message types each role may send to whom and
that each message fits its schema, regisseur the lifecycle and budgets, and branch protection
who merges. None of that depends on a prompt. What an agent is told only *describes* those rules,
so it doesn't waste turns on refusals, and says how the team wants the work done.

This design moves the second part to where it belongs: the platform says how its tools and
lifecycles work, generated from what it enforces; the instance says how its team works. Today
both are written by hand in the platform. It continues [architecture.md](../architecture.md#knowledge-skills)
("each role is given its set of skills") and [instances.md](instances.md#scope) ("Later: the
skills each role is given"). Steps 2 and 3 are built (instructions and the generated contract; skills from the instance); the rest isn't.

## Why

- **The team's way of working is compiled into the platform.** The worker's and the lead's
  instructions are Rust strings in regisseur (`preamble` and `lead_preamble` in `serve.rs`). The
  lead's says to review a pull request at 1280 and 390 wide, send `propose-review` to the human
  and never send to the worker: one team's choices. A second instance, or a new role, can't be
  told anything else without changing regisseur.
- **Skills are baked into the guest image**, the same for every role and every instance, and a
  change needs the image rebuilt. One of them, `seeing-a-page`, is about this repo's own web app
  (`web/`): knowledge of one team's code, shipped to every agent.
- **What's enforced is described by hand, and drifts.** `ready-for-review`'s fields were written
  in the schema, the worker's instructions and the mime skill. Agents guessed the rest: 25 of 31
  refusals in early December were `ready-for-review` with made-up fields. Writing the fields into
  the instructions on 12 December cut that to 1 in 26 sends. Generating them from the schema
  (ticket `mime-schemas`) makes that hold for every type.

## Principles

1. **Enforced by tools, described from the same source.** What an agent is told about a rule is
   generated from the rule itself (a schema, a channel), never copied by hand.
2. **The platform owns its mechanisms; the instance owns its practice.** How mime works, what
   `ready-for-review` must carry and what a pull-request lifecycle expects are the platform's.
   How to review, what to check and what a role is for are the instance's.
3. **Nothing per role name in the platform.** The platform knows lifecycles (`delivers =
   "pull-request"` or `"messages"`), not "worker" and "lead". Those are the instance's names.
4. **Only what the role needs.** An agent sees the types it may send and the skills its role is
   given, not the whole library (deny by default applies to knowledge too).

## What an agent is told

At spawn, regisseur puts together three parts:

| Part | Owner | Source | Can the instance change it? |
|---|---|---|---|
| **The role's instructions**: what the role is for, how the team works | instance | `roles/<role>.md` in the instance repo; a platform default per lifecycle when there's none | Yes, entirely |
| **The contract**: the lifecycle's rules (deliver from this branch, send `ready-for-review` when pushed; or stay open until stopped) and, for each type the role may send, to whom and its fields with their descriptions | platform | the lifecycle's text in regisseur, and the schemas of the role's channels | No: regisseur's code relies on it, so it's always there |
| **Skills**: procedures | instance (role skills), platform (tool skills: how to use mime) | `skills/<name>/SKILL.md` in the instance repo; the mime skill in this repo, its type lists generated | The instance picks role skills; tool skills come with the tools the role has |

The first prompt is the role's instructions, then the contract, then the task message, as today.
Everything outside the instructions file is generated, so a new type, field or channel reaches
every agent that can use it with no prose edited.

### What the VM may reach

`question`, `answer` and `progress` are regisseur's own types (fixed schemas, `text` required), so
the sentence below is true of every instance; the channels still decide who may send them.

Beside the `question` sentence, for every role, the contract says what the role's VM may reach,
generated from the instance's `allow` so it can't drift: the names as written, with no `@credential`
and no secret ("Your VM may reach: api.anthropic.com, github.com, …. Everything else is refused by
policy. A refused connection isn't an outage: don't retry it or look for a way around it."). A role
with an empty `allow` is told that nothing outside is reachable. A role that can send `question` is
also told what to do for a site not on the list: first use what's there (the guest image's packages,
the registries on the list); if the task truly can't be done or checked without the site, ask once
with `question` (the name, what for, what it would do without it) and go on meanwhile; otherwise
don't ask, and say in the pull request what it couldn't run or check, and why. It doesn't ask twice
for the same site in one ticket. The human answers; if they agree they add the name to the instance's
`allow` and tell the agent it's there after the next deploy. An agent never changes its own list.

## Format

In `instance.toml`, per role:

```toml
[roles.lead]
delivers = "messages"
instructions = "roles/lead.md"          # optional: the lifecycle's default otherwise
skills = ["reviewing-a-pull-request", "seeing-a-page"]   # folders under skills/

[roles.worker]
delivers = "pull-request"
instructions = "roles/worker.md"
skills = ["seeing-a-page"]
```

An instructions file is Markdown with a few placeholders, replaced at spawn: `{role}`,
`{ticket}`, `{workspace}`, `{repo}`, `{branch}` (pull-request roles), `{clones}` and `{work}`
(message roles). No conditionals or loops: anything that needs logic is the platform's contract.

A skill is a folder with a `SKILL.md` (name and description in its front matter), the format
Claude Code reads and others are adopting.

## How skills reach the VM

Copied in at spawn, as the credentials are: regisseur copies the role's skill folders into the
directory the harness reads them from. That's a new key in the harness adapter, e.g. `skills =
"/home/agent/.claude/skills"` for Claude Code. The VM's disk keeps them through parking.

- **Spawn only.** An agent keeps the skills it started with until its ticket ends; a change
  reaches the next agent. A ticket isn't worked on under two versions of a procedure.
- **Not in the image.** The image keeps the tools (mime, git, gh, a browser, fonts) and no
  skills. A skill change is a commit to the instance repo, with no image rebuild.
- [architecture.md](../architecture.md#knowledge-skills) planned a read-only disk attached by
  jete. Copying is simpler, needs nothing new in jete, and survives parking; a disk can come
  later if skills grow large.

## What `regisseur check` verifies

- Every instructions file and skill named exists; each skill has a `SKILL.md` with a name and
  description.
- Every placeholder in an instructions file is one the role's lifecycle fills.
- Every field of every type a role may send has a description (a warning for the instance's
  types, from `mime-schemas`).
- A type named in backticks in an instructions file, such as `` `propose-review` ``, is one the
  role may send or receive. That catches instructions written for a channel that no longer
  exists.

## Steps

| Step | What | Who |
|---|---|---|
| 1 | **`mime-schemas`**: a description on every field, `mime types TYPE`, refusals that carry the schema, the field lists generated, `check` warns on undescribed fields | a worker (queued 20 December 2026) |
| 2 | **Instructions from the instance.** `instructions` per role; the contract generated; today's text split into the platform's lifecycle defaults and the team's part. This repo's instance gets `roles/worker.md` and `roles/lead.md` with today's team-specific text, so the agents' first prompt is the same as before, which a test compares. | built (`instructions`, the generated contract, `check`); the instance files by the human |
| 3 | **Skills from the instance.** `skills` per role, the harness adapter's `skills` directory, the copy at spawn; `seeing-a-page` and the lead's reviewing procedure move to this repo's instance. The image drops its skills (one rebuild). | built (`skills`, the harness's `skills` directory, the copy at spawn, `check`; the tool skill `mime` is regisseur's); the instance files and the image rebuild by the human |
| 4 | **Agents propose skills.** An agent that finds a repeatable procedure proposes it by pull request to the instance repo, and the human reviews it like code ([architecture.md](../architecture.md#knowledge-skills)). | later |

**Done when** a new role is pure configuration: an instance adds a `tester` role that delivers a
pull request, with its own instructions, one skill of its own and a `test-report` type to the
lead, and its agent is told all of it correctly, with no change to regisseur.

## What doesn't change

- **Lifecycles are code.** A role that delivers something other than a pull request or messages
  needs a new lifecycle in regisseur. The two cover the roles in sight (planner, reviewer,
  tester).
- **Protocol types stay the platform's.** `task`, `ready-for-review`, `review`, `conflict` and the
  other types regisseur reads or writes are defined in `crates/regisseur/types/`. The instance
  permits them through channels, and doesn't redefine them: regisseur's code reads their fields.
  The instance defines every other type.
- **Enforcement.** Nothing here moves a rule into a prompt. A role told the wrong thing is still
  refused by mime and barre.

## Open questions

1. **Shared skills across instances.** With several instances on one pool, a skill used by all
   of them is copied into each instance repo. A shared skills repo, named by instances, could
   come later; copying is enough until there are two instances.
2. **What the agent was told, on the record.** Recording the first prompt and the skills' commit
   with the ticket (in regisseur's event record, or the ticket page) makes "why did it do that"
   answerable later. Proposed: yes, as a hash and the instance commit in `agent.spawned`.
3. **Skills for the lead's review.** The lead's reviewing procedure is part instructions, part
   skill today. Step 3 decides which part is which.
