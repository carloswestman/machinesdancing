---
name: mime
description: Talk to the human, the system or other agents through the message bus with the `mime` command - ask the human a question when you're blocked on a decision that's theirs, report progress, say your work is ready for review, read messages sent to you. Use it whenever your task says to message someone, or you need an answer only a person can give.
---

# mime: the message bus

`mime` is how you talk to anyone outside this machine: the human, the system that gave you your
task, or other agents. Every message has a **type**, a **recipient** and a **JSON body** that must
match the type's schema. The bus refuses anything your configuration doesn't declare, and says
why. It knows who you are; you can't send as anyone else.

## First: see what you may send

```bash
mime types
```

It prints, as JSON, the types you may `send` (each with its recipient and its JSON Schema) and the
types you may `receive`, and from whom. Read it before your first message: types and schemas
differ from one setup to another, and nothing here replaces them.

## Sending

The body is JSON on standard input. `--ref` names what the message concerns (a pull request URL,
a commit, a file path); repeat it for several.

```bash
mime send question --to human --ref https://github.com/OWNER/REPO/pull/12 <<'BODY'
{"text": "The README has two install sections. Merge them, or keep both?"}
BODY
```

It prints the message's id. If the message is refused, it says why on stderr and exits with code
1: a type the channel doesn't carry, a recipient you can't reach, or a body not matching the schema
(with where in the body). Fix the message and send it again; don't work around the bus.

Recipients are `human`, `system`, or another agent's VM id when your task gives you one.

## Asking a question

When you're blocked on a decision that's the human's to make:

1. Do the parts of the task that don't depend on the answer first.
2. Send the question (the type `mime types` lists for asking), with enough context to answer it
   without looking anything up, and refs to what it's about.
3. **End your turn**: say you've asked and are waiting for the answer. Don't poll, sleep or guess.

The answer comes back as your next prompt. Then carry on.

## Reading messages

Messages sent to you arrive as your next prompt when your turn ends. You can also look yourself:

```bash
mime inbox                  # the messages waiting, one JSON line each; they're then read
mime wait --timeout 600     # waits for a message and prints it; exit code 1 if none came
```

A message is handed over once: whatever `mime inbox` printed won't arrive again.

## Notes from the human

A message of type `note` is the human telling you something without being asked. It comes as your
next prompt, with its id. In that same turn:

1. Send a `reply` to `human` with `"note"` set to the note's id, and `--ref` the note's own refs
   (the ticket it concerns):

   ```bash
   mime send reply --to human --ref TICKET_URL <<'BODY'
   {"text": "Switched to the old API; pushed in abc1234.", "note": "NOTE_ID"}
   BODY
   ```

2. Then carry on with your task. A note isn't a new task unless it says so. If it changes your
   plan, say so in the reply.

If you were waiting on a question, the note isn't its answer: it's still open.

## Saying the work is ready

When the pull request is open and your last commit is pushed, send `ready-for-review` to `system`
with exactly these fields (`mime types` shows the schema): `pull_request` (the pull request's URL),
`head` (the output of `git rev-parse HEAD`, not `commit`) and `summary`.

```bash
mime send ready-for-review --to system <<'BODY'
{"pull_request": "PR_URL", "head": "40-hex-chars", "summary": "What changed."}
BODY
```

## Proposing a ticket

If you find something outside your own ticket (a bug next door, a missing test), don't fix it in
your pull request and don't leave it as a line in the description. If `mime types` lists
`propose-ticket`, send one: it lands as a draft that the human queues, edits or discards.

- Propose only what is outside your ticket. Your ticket's own work stays in your pull request.
- Write it as the human would want to read it: what to do, why, and when it is done. `id` is
  lowercase letters, digits and dashes, and not one a ticket has used; `repo` and `role` are
  optional. Nothing else is taken: no state, no other field.
- Name it in your pull request's description, then carry on with your task.

```bash
mime send propose-ticket --to system <<'BODY'
{"id": "graph-replay-jump", "title": "The graph jumps when a replay starts",
 "text": "What: ...\n\nWhy: ...\n\nDone when: ..."}
BODY
```

You get a `proposed` message back: `outcome` `draft`, with the ticket file's URL in its refs, or
`refused` with the reason (an id in use, an unknown repo, too many open drafts of yours). It is not
a task and needs no answer; if it was refused and you still want it, fix it and propose again.

## Reviewing a pull request

Only if `mime types` lists `propose-review`. When the system tells you (`progress`) that a ticket
you proposed is in review, with the pull request in its refs:

1. Fetch the branch into your read-only clone and check it out (`git fetch origin ticket/ID`,
   `git checkout FETCH_HEAD`). Note the commit (`git rev-parse HEAD`). If you've already sent a
   review for that commit, stop: never review a commit twice.
2. Read the ticket (in the work repo's `tickets/`) and the diff against main.
3. Run what the ticket's done-when names: `cargo test` and clippy for the crates it touches,
   `npm test`, `tsc`, the build.
4. For a web change: `npm run build`, then `node scripts/shoot.mjs PATH` at 1280 and 390 (the
   seeing-a-page skill), and look at the PNGs yourself.
5. Send `propose-review` to `human`, with `--ref` the pull request and the ticket:

   ```bash
   mime send propose-review --to human --ref PR_URL --ref TICKET_URL <<'BODY'
   {"pull_request": "PR_URL", "verdict": "approve|changes|comment", "text": "Markdown..."}
   BODY
   ```

   The text is the review as the human would post it. Evidence stays text: say which commit you
   reviewed, what you ran and its results, what you saw at 1280 and at 390, and **what you couldn't
   check**. The screenshots themselves can't leave the VM.

The done-when is the least a change must do, not what makes it good. A change that leaves the page
or the code worse than before (an empty gap, a lost control, a new way to fail), or that you
couldn't see when it's a web change, is `changes` or `comment`, not `approve`, even when the
done-when passes. Say what's worse and what would fix it.

You never post on GitHub and never send to the worker: the human reads your proposal and decides.

## When it can't connect

`can't reach the bus` means this VM isn't attached to it, or the bus isn't running. Say so; it
isn't something you can fix from inside the VM.
