# An instance

This is one team's setup of machinesdancing:
who the agents are, what they may reach, how they talk to you, and how your team wants the work
done. It is complete: `regisseur check .` accepts it as it is. Nothing here is a secret; it names
credentials, and their values live on the host.

`scripts/new-instance DIR` (in machinesdancing) copies it, fills in your GitHub owner and repos,
and makes a git repo of it. That repo is private, usually, and changes to it are reviewed like
code, since it decides what an agent may do.

## What each file is

| File | What it is |
|---|---|
| `instance.toml` | The whole configuration: roles, repos, message types and channels, and regisseur's settings (the work repo, its App, how many agents at once, its rules). Comments say what each part does. |
| `roles/lead.md` | What the **lead** is told: it talks with you, reads the code, proposes tickets. Delivers messages, no code. |
| `roles/worker.md` | What the **worker** is told: it takes a ticket and delivers a pull request. |
| `skills/writing-a-pull-request/` | An example skill: a procedure a role is given, named in the worker's `skills`. A skill is a folder with a `SKILL.md`. |
| `mime/` (not in the template) | Where the instance's own message types go, as JSON Schema files named in `[mime.types]`. Every field has a `description` (agents read it) and the type an `x-headline` (the field the web app leads with). regisseur's own types (`task`, `note`, `question`, `answer`, `progress`, `ready-for-review`, ...) aren't here: they come with it, and defining one is ignored, with a warning. What each carries and who reads it: [`docs/design/message-types.md`](https://github.com/carloswestman/machinesdancing/blob/main/docs/design/message-types.md) in machinesdancing. |

The instructions say *how your team works*. The rules of the system (who may send what, where a
VM may connect, the pull-request lifecycle) are enforced by the tools, and regisseur adds them to
what an agent is told, so don't repeat them.

## Change first

1. **`roles/worker.md` and `roles/lead.md`**: replace the generic text with how your team wants
   the work done.
2. **`[[repos]]`** in `instance.toml`: the repos the roles work on, and which roles may.
3. **`allow`** in each role: the sites its VM may reach. Add what your builds need (a package
   registry, say); everything not listed is refused.
4. **Budgets and `max_agents`**: how many turns and tokens a ticket may use, and how many agents
   run at once. The defaults are modest.
5. **`[roles.worker.parking]`**: how soon an idle worker is put to sleep to free its slot.

## How it fits with the rest

- **The work repo** (`[regisseur] work`) is a separate private repo holding the tickets, one file
  each in `tickets/`. regisseur reads and commits there; you write tickets there (or in the web
  app). It lives beside this repo, under the same owner.
- **The GitHub Apps** are the agents' identities. Each name in `instance.toml` (`NAME-lead`,
  `NAME-worker`, `NAME-regisseur`) is an App that you create with `scripts/create-github-app`
  and install on the repos it needs: the lead's read-only, the worker's with write, regisseur's on
  the work repo, this one and the repos the roles work on (it reads their pull requests). The
  App's key goes on the host, never in a repo.
- **The host** reads this repo from GitHub, so push it. regisseur is installed by your
  inventory's `host.yml` (machinesdancing's getting-started guide), or, building from source, with
  `MD_INSTANCE=/path/to/this/checkout scripts/install-regisseur`.

Check after every change: `regisseur check .` (add `--work PATH` to check a checkout of the work
repo's tickets too).

## A first ticket

Commit this as `tickets/hello.md` in the work repo:

```markdown
---
title: "README: say how to run the tests"
state: queued
role: worker
---

The README doesn't say how to run the tests. Add a short "Testing" section with the command.

Done when: the section exists, the command in it runs and passes, and the pull request says so.
```

Within a minute regisseur starts a worker on it. Use `state: draft` to write one without
starting it.
