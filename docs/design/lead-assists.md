# A lead that assists — design

The lead today hears about the tickets it proposed, and nothing else. A worker's question, its
progress and the reviews on its pull request reach only the human, who reads each one, works out
the answer, types it, and copies the lead's proposed review onto GitHub. In practice what makes the
work move is someone who reads every message as it arrives and has the answer ready: "the worker
asks X; the ticket says Y; I'd answer Z", or a review ready to post. This design gives the lead
that job, and gives the human a button for each thing the lead proposes, so a decision is one
click instead of typing or copying.

It answers [lead.md](lead.md#open-questions)'s open question 2 (posting reviews) without its
objection: nothing the lead writes reaches a worker unless the human sends it.

## What stays true

- **Agents never talk to each other.** The lead reads copies of worker messages and proposes
  answers to the human. It has no channel to a worker, and no worker has one to it. Every word that
  reaches a worker is the human's: typed, or a proposal the human sent.
- **The human decides, the system acts.** A button sends the human's decision. The web app holds no
  GitHub write access: regisseur checks the decision and carries it out with its own App, as it
  writes tickets today.
- **One button, one declared thing.** Buttons belong to typed proposals, never to free text. "Do
  what the agent suggested" on prose would mean whatever the prose meant. A typed proposal's button
  does exactly what its type says, with fields that were checked.

## The parts

### 1. Worker messages are copied to the lead

A rule:

```toml
[[regisseur.rules]]
on = "worker.message"                    # a worker sent the human one of these types
do = "copy-to-lead"                      # `progress` from `system` to the running lead
types = ["question", "progress"]
```

regisseur sends the running lead (there's at most one) a `progress` from `system`: which ticket,
which agent, the type, and the worker's text, with `refs` naming the message, the ticket's file and
its pull request if it has one. No lead running: nothing is sent, and nothing is kept for later.
A lead that starts reads the tickets with `gh` as it does today.

Every copy wakes the lead for a turn, so copies wait while the lead is in a turn and reach it
together at the next one (mime already queues for an agent in a turn). The lead's budget is the
limit: a spent budget blocks the lead as it does today, and the copies stop.

A worker's text now reaches another agent's prompt. That is the point, and its risk is bounded
here: the lead is read-only, can't send to workers, and everything it proposes is read by the
human before anything happens.

The lead's instructions say what to do with a copy: look at the ticket and the code, then answer
with `reply` to the human, or with `propose-answer` (below) when it has an answer the worker could
use. Silence is fine when there's nothing to add.

### 2. `propose-answer`

From the lead, to the human: an answer to a worker's question, as the human would send it.

| Field | Type | Required | Description |
|---|---|---|---|
| `message` | string | yes | The id of the worker's `question`, from the copy's `refs`. |
| `text` | string | yes | The answer, as Markdown. |

Read by: the web app. mime checks the schema; the web app checks, before it shows the buttons, that
the message is a worker's `question` to the human that hasn't been answered since.

**Where it shows.** Under the worker's question, in the ticket's conversation, with **Send**,
**Edit** and **Ignore**. Send sends the human's `answer` to the worker through the path the answer
box uses today, carrying `proposal` (the `propose-answer`'s id) so the record says where the text
came from. Edit fills the answer box with it. In the lead's own conversation the proposal is one
line linking to the ticket. An answer the human typed meanwhile retires the proposal: it stays in
the record, without buttons.

No regisseur action: the human's answer to a worker is already a human message.

### 3. Posting a review through regisseur

The lead's `propose-review` gains one optional field, `commit`: the head it reviewed. The skill
already asks the review's text to name it.

The ticket's proposed review gets **Post** (and **Edit**, then Post). Post sends regisseur a new
viewer operation:

```json
{"op": "post-review", "ticket": "ID", "proposal": "MESSAGE-ID", "verdict": "changes", "text": "..."}
```

regisseur refuses it, and says why, unless:

- the instance turns it on (`[regisseur] post_reviews = true`);
- the proposal is an accepted `propose-review` for this ticket's pull request;
- the ticket is in `review`;
- the proposal names a `commit`, and it is still the pull request's head;
- the verdict is approve, changes or comment.

Then it posts the review with its own App, with a token minted for that repo and that call
(`pull_requests: write`), and records `review.posted`: the ticket, the proposal, the verdict,
whether the human edited it, and `via: "viewer"`. The posted review is by regisseur's App, not the
role's, so `send-review` sends it to the worker as any other review: "changes" goes straight back
to the worker, with no copying.

The web app's copy-and-open button stays for instances that don't turn it on.

**Whose name.** The review shows as regisseur's App bot. That is honest: the human decided, the
system posted. A repo whose rules require a person's approval before merging may not count the
bot's: there, the human still approves on GitHub, and the posted review carries the substance.

**Its App** needs `pull_requests: write`, added to regisseur's App by the human. Tokens stay
narrowed per call, and agents never see them.

## What it doesn't do

- **Merge.** Still the human's, on GitHub. A merge button could later go through the same viewer
  path, refusing when the head moved since the review, if the need shows.
- **Answer without the human.** No proposal is sent by a rule or a timer. Earning that is the
  operating design's autonomy step, and starts from this record of proposals and what the human did
  with them.
- **Copy reviews or merges to the lead.** It reads pull requests itself, and `notify-proposer` tells
  it about its own tickets.

## Instances

Each part is opt-in in `instance.toml`: the `copy-to-lead` rule and its `system → lead: progress`
channel, `propose-answer` on the `lead → human` channel, and `post_reviews`. `regisseur check`
warns when an instance turns on half of a part (the rule without the channel, the type without the
rule). The lead's instructions in each instance say what to do with a copy.

## Milestones

| | Goal | Done when |
|---|---|---|
| A1 | The lead follows the work | With `copy-to-lead`, a worker's question on any ticket reaches the running lead as `progress`, with the message's id in `refs`, while copies sent during a turn arrive together at the next. The lead answers the human with `reply`. No lead running: nothing is sent, nothing fails. |
| A2 | Proposed answers | The lead sends `propose-answer`; the ticket shows it under the question with Send, Edit and Ignore; Send delivers the human's `answer` to the worker with `proposal` in the record; a typed answer retires it. |
| A3 | Reviews posted through regisseur | Post on a proposed review posts it on GitHub as regisseur's App, after the checks above; a moved head, a ticket not in review, or an instance without `post_reviews` is refused with the reason; `review.posted` is recorded; "changes" reaches the worker through `send-review`. |

**Built (A1).** `copy-to-lead` on `worker.message`, with `types` (required, checked at load against
what a worker may send to the human), and the `system → lead: progress` channel (required, as for
`notify-proposer`). Differences from the sketch above:

- `worker.message` isn't an event on the bus: regisseur reads a worker's accepted messages to the
  human from mime's record when the worker's turn ends, so a copy leaves at the turn's end, not
  the moment of sending. A question ends the turn anyway; mid-turn `progress` waits.
- No new batching: the runner already hands all pending messages to the next turn together; a
  test shows three copies sent in a lead turn make one more turn.
- Only an active lead with a live VM gets copies; a parked lead gets none (as `notify-proposer`).
- The lead's own messages to the human are never copied back to it.
- `lead.copied` is the event recorded. The lead's contract has one added sentence when the rule
  is on; `regisseur check`'s warnings for half-configured parts are left for A2.

A1 stands alone and is worth doing first: it is most of the value, and it shows whether the copies
are useful or noise before the buttons are built.

## Open questions

1. **Which types to copy.** Questions and progress to start. `ready-for-review` for tickets the lead
   didn't propose, if the human wants it to review those too.
2. **Noise.** A chatty worker's progress could cost the lead many turns. If it does: copy only
   questions, or batch progress into one copy per ticket per turn.
3. **Proposals in the Lead tab.** One line each to start; a list of what's waiting for the human
   across tickets, if the lines get lost.
