# Message types

<!-- Generated from crates/regisseur/types/*.json by scripts/gen-message-types. Do not edit: a test fails when this file and the schemas disagree. -->

What an instance can send on mime ([mime.md](mime.md)): the platform's types, listed below, and the
instance's own.

- **Platform types** come with regisseur: their schemas are in `crates/regisseur/types/`, and an
  instance names them in its channels but doesn't define them (defining one is ignored, with a
  warning from `regisseur check`).
- **An instance's own types** are JSON Schema files named in `[mime.types]` of its `instance.toml`,
  for what only that instance needs.
- **A type is the platform's** when code reads it (regisseur acts on it, or the web app renders it
  specially), or when it needs its own permission. Otherwise it is the instance's.
- **Channels decide who may send any type**, to whom: `[[mime.channels]]` in `instance.toml`. A
  type no channel carries can't be sent. A channel naming a type that is neither the platform's nor
  the instance's is an error from `regisseur check`.

`ticket` (a ticket's front matter, `crates/regisseur/types/ticket.json`) is not a message, and is not here.

## answer

From the human to an agent: the answer to its question.

Read by: the agent; the web app, which shows it in the conversation.

| Field | Type | Required | Description |
|---|---|---|---|
| `text` | string | yes | The answer. |

## conflict

From the system: main moved, and merging it into your branch conflicts. Merge it yourself, resolve the files, push, and send ready-for-review again.

Read by: the agent.

| Field | Type | Required | Description |
|---|---|---|---|
| `files` | string[] | yes | The files that conflict. |
| `main` | string | yes | The commit of main (40 hex characters) that conflicts with your branch. |
| `pull_request` | string | yes | The URL of your pull request. |

## not-ready

From the system: the work isn't ready for review yet, and why.

Read by: the agent.

| Field | Type | Required | Description |
|---|---|---|---|
| `reason` | string | yes | Why the work isn't ready for review yet. |

## note

From the human: something to tell you, not an answer to a question. Answer it with a reply that same turn, naming this message's id in note, then carry on with your task.

Read by: the agent.

| Field | Type | Required | Description |
|---|---|---|---|
| `text` | string | yes | What the human tells you. |
| `refs` | string[] | no | URLs the note concerns, such as the ticket. |

## nothing-to-do

From a worker on a scheduled ticket, to system: the check found nothing to change, so there is no pull request. regisseur marks the ticket done with your text as the reason and removes the VM. It is refused on a ticket no schedule made.

Read by: regisseur: it marks a scheduled ticket done, with the text as the reason.

| Field | Type | Required | Description |
|---|---|---|---|
| `text` | string | yes | What you checked and why nothing needs changing, in a sentence or two. |
| `refs` | string[] | no | What the check looked at: URLs, paths or ids. |

## progress

What became of a ticket: regisseur tells the lead about the tickets it proposed, and the lead may pass it on to the human.

Read by: the agent (the lead); the web app.

| Field | Type | Required | Description |
|---|---|---|---|
| `text` | string | yes | What happened, in a sentence: the ticket and its new state. |

## propose-review

From the lead, to the human: a review of a pull request, as the human would post it. A proposal: nothing is posted on GitHub. `verdict` is approve, changes or comment. `text` is Markdown, up to 64 KiB: say which commit it reviewed, what you ran and the results, what you saw at each width (for a web change), and what you couldn't check. `refs` name the pull request and the ticket. Give `commit`, the head you reviewed: the human's Post button needs it, and regisseur refuses to post if the pull request's head has moved since.

Read by: the web app, which shows the proposed review to the human.

| Field | Type | Required | Description |
|---|---|---|---|
| `pull_request` | string | yes | The URL of the pull request reviewed. |
| `text` | string | yes | The review, as Markdown: the commit reviewed, what you ran and its results, what you saw (for a web change), what you couldn't check. |
| `verdict` | one of approve, changes, comment | yes | approve, changes or comment. |
| `commit` | string | no | The head of the pull request you reviewed, 7 to 40 hex characters. Without it the review can't be posted through regisseur. |

## propose-ticket

From an agent: a ticket for work outside your own ticket. It lands as a draft that the human queues, edits or discards; regisseur answers with `proposed`. Write it as the human would want to read it: what to do, why, and when it is done. Your own ticket's work stays in your pull request. Give an id of lowercase letters, digits and dashes that no ticket has used; `repo` (OWNER/REPO) and `role` are optional. Nothing else is taken: no state, no other field.

Read by: regisseur: it writes the draft.

| Field | Type | Required | Description |
|---|---|---|---|
| `id` | string | yes | The new ticket's id: lowercase letters, digits and dashes, not one a ticket has used. |
| `text` | string | yes | The ticket's body: what to do, why, and when it is done. |
| `title` | string | yes | The ticket's title, one line. |
| `repo` | string | no | OWNER/REPO |
| `role` | string | no | The role that should do it; optional. |

## proposed

From the system: what became of the ticket you proposed. `draft`: it was written as a draft, and refs has its file's URL. `refused`: reason says why; fix it and propose again if you still want to. Nothing for you to do either way: carry on with your task.

Read by: the agent.

| Field | Type | Required | Description |
|---|---|---|---|
| `outcome` | one of draft, refused | yes | draft: it was written as a draft. refused: reason says why. |
| `ticket` | string | yes | The id you proposed. |
| `reason` | string | no | Why it was refused. |

## question

From an agent to the human: a question you need answered before you can go on. Ask only what the ticket and the code don't tell you, and say what you would do if there were no answer.

Read by: the web app, which shows it to the human; regisseur, which waits for the answer.

| Field | Type | Required | Description |
|---|---|---|---|
| `text` | string | yes | The question, in a few sentences a person can answer without reading the code. |
| `options` | string[] | no | The answers you can see, if there are a few; optional. |

## ready-for-review

The work is done: its pull request is open, and its last commit is pushed. The system checks both.

Read by: regisseur: it checks the pull request and the commit.

| Field | Type | Required | Description |
|---|---|---|---|
| `head` | string | yes | The output of `git rev-parse HEAD` after the last push: 40 hex characters. |
| `pull_request` | string | yes | The URL of the pull request, https://github.com/OWNER/REPO/pull/N. |
| `summary` | string | yes | What changed, in a few sentences. |

## reply

To the human: your answer to a note they sent. Name the note's id in note. If the note changes your plan, say so.

Read by: the web app.

| Field | Type | Required | Description |
|---|---|---|---|
| `note` | string | yes | The id of the note you answer. |
| `text` | string | yes | Your answer to the note. |
| `refs` | string[] | no | URLs the reply concerns, such as the ticket. |

## review

From the system: someone reviewed your pull request. Read it with gh, address it, push, and send ready-for-review again.

Read by: the agent.

| Field | Type | Required | Description |
|---|---|---|---|
| `by` | string | yes | Who reviewed. |
| `pull_request` | string | yes | The URL of your pull request. |
| `review` | string | yes | The review's URL: read it with `gh`. |
| `state` | one of changes-requested, commented | yes | changes-requested or commented. |

## task

The work, from the system: a ticket, as the human wrote it, and where its clone is. A role that delivers a pull request has a repo and a branch; one that delivers messages has repos, read only, and no branch.

Read by: the agent: it is what the agent starts with.

| Field | Type | Required | Description |
|---|---|---|---|
| `text` | string | yes | The ticket, as the human wrote it. |
| `ticket` | string | yes | The ticket's id. |
| `title` | string | yes | The ticket's title. |
| `workspace` | string | yes | The directory holding the clone or clones. |
| `branch` | string | no | The branch to deliver from. |
| `repo` | string | no | OWNER/REPO of the clone you deliver a pull request in. |
| `repos` | string[] | no | OWNER/REPO of each read-only clone you work with. |
