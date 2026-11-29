# Using the web app

The web app is your view of the system, and the one place you can answer an agent or stop a ticket
without a shell ([web-app.md](../design/web-app.md) is the design). It shows what mime and
regisseur record; it holds nothing of its own, so reloading the page or restarting the app loses
nothing. This guide is for day to day use. Installing it is in
[development.md](development.md#running-the-web-app).

What it does today: the tickets list, a ticket's conversation, answering, stopping, and a live
feed. The graph, the dashboard's charts and the egress view in the design are not built yet.

## Opening it

Open `http://ADDR:8080/` in a browser on the same private network as hemlock (its tailnet, on
hemlock). `ADDR` is the address in `listen` in `/etc/webapp/config.toml`, or a name from its
`allowed_hosts`. There is no login: whoever can reach it acts as you, so don't expose that address
anywhere else. From outside the network it doesn't answer at all.

If the page says **403** or "reload the page" after you've left it open a long time, or after the
app restarted, reload it: a write needs a fresh token, and the page fetches one on load.

## The first page

The header shows the **slots** (agents running, of the maximum, and how many tickets are queued)
and the state of the connections (see [A tool shown as down](#a-tool-shown-as-down)).

Below it, top to bottom:

- **Waiting for you**: every question an agent has asked you and you haven't answered, with how
  long it has waited. Open the ticket to answer. This is the part to check first.
- **Tickets**: every ticket that isn't finished, the ones that need you first. Each card shows:
  - its name and title, and its **state** (`queued`, `in-flight`, `review`, `blocked`, …, as in
    [regisseur.md](regisseur.md#a-ticket)) with the reason, if there is one;
  - a **? question waiting** mark when an agent waits for you;
  - each agent: its role and VM, whether it's *in a turn* (working) or *waiting*, its **turns**
    and **tokens** used against the [budget](regisseur.md#budgets) (the number turns red from 90%
    of it), and why it's blocked, if it is;
  - the pull request, as a link to GitHub. Review and merge there: the web app doesn't.

  Below them, quieter, the most recently **finished** tickets, each with its state, pull request,
  when it finished, and the turns and tokens it used. A ticket regisseur can't read shows as
  `✕ invalid ticket`, with why; fix the file as in [regisseur.md](regisseur.md#when-somethings-wrong).
- **Live**: the feed of what's happening ([what the kinds mean](#the-feed)).

## A ticket's conversation

Click a ticket's name. The page shows:

- **The conversation**, as a chat: the `task` regisseur sent, the agent's progress and questions,
  your answers on the right, and reviews, conflicts and `not-ready` checks, each with who sent it
  to whom, its type, its time and its refs (links open on GitHub). It comes from mime's record, so
  it includes what mime *refused* (marked `✕ refused`, with why). Text is always shown as text.
- **Agents**: each agent's turns, tokens and budget, as on the list.
- **Events**: the feed for this ticket only, since you opened the page.
- The ticket's state, reason and pull request on top.

A very long record is searched only in its oldest part; the page says so when that happens.

## Answering a question

An agent's `question` to you is marked **? waiting for an answer**, glows amber, and has an answer
box under it. Type the answer and press **Answer** (or Ctrl/Cmd+Enter). It's sent to that agent as
`human`, through mime, with the question's id as its ref, and appears in the chat at once. The mark
goes away: the question is answered.

If it fails, the box says who refused and why (mime's own words, say that the answer was refused,
or that the question is no longer open) and that nothing was sent. Your text stays in the box.

You can also answer from the shell with `mime send` ([regisseur.md](regisseur.md#while-it-works));
the web app marks its own answers `via: viewer` in mime's record.

## Stopping a ticket

On a ticket that isn't finished, **Stop this ticket** asks first. Confirming with **Stop it**
makes the ticket `cancelled` and removes its VM; an agent in the middle of a turn loses that turn,
and it can't be undone from the page (it's the same as `regisseur stop`, see
[regisseur.md](regisseur.md#stopping-one)); to start it again, set `state: queued` in the ticket. **Keep it running** backs out. A finished ticket has no button.
If regisseur refuses, the page shows its words and the ticket is unchanged.

That's all it can change. It doesn't write tickets, merge or approve; those are commits and GitHub.

## The feed

Each line in **Live** has a mark, a word and the source (`mime` or `regisseur`) with the time. The
colour is never the only signal. In order of weight (from [web/STYLE.md](../../web/STYLE.md)):

| Mark | Word | Means | What to do |
|---|---|---|---|
| `?` amber | question waiting | An agent asked you something | Answer it |
| `■` violet | blocked | A ticket or agent is blocked (budget, failed turns, a VM that's gone, …) | Read the reason; fix it as in [regisseur.md](regisseur.md#when-somethings-wrong), then set `state: queued` in the ticket (the web app can't) |
| `✕` red | refused | mime didn't accept a message (with why) | Usually nothing: it's the bus doing its job. A burst of them is worth a look |
| `●` cyan | active | An agent is working | Nothing |
| `✓` green | ok | Allowed, or a tool that's up | Nothing |
| `!` grey | error | A fault on the way that regisseur usually retries, such as a GitHub 502 | Nothing, unless it repeats |
| `›` grey | told | The system told an agent something: a `not-ready` or a `conflict` | Nothing; the agent acts on it |
| `·` | (none) | Anything else: states, turns, plain messages | |

The feed starts with the last hour on load and then follows live. Only the first two kinds glow.

## A tool shown as down

The header shows `regisseur up` or `mime up` in green, and **`regisseur down`** or **`mime down`**
in red when the web app can't reach that tool (hover for the error). Also `live` in cyan when the
event stream works, or `stream lost: …` / `connecting…` in violet when it doesn't.

- **A tool down**: the web app is fine, the tool isn't, or its viewer socket is missing. The page
  keeps showing what it last saw, with "Showing what was last seen", and retries. On hemlock:

  ```bash
  systemctl status regisseur mime            # running?
  journalctl -u regisseur -u mime -o cat -n 50
  ls -l /run/regisseur/viewer.sock /run/mime/viewer.sock
  ```

  Restart the tool if it's stopped. If it runs but its viewer socket is missing, it was started
  without `--viewer-group webapp`: reinstall it with its `scripts/install-*` script
  ([development.md](development.md#the-viewer-sockets)).
- **The stream lost**: the web app itself, or the network to it, is the problem. Reload the page;
  if it stays lost, `systemctl status webapp` and `journalctl -u webapp -o cat -n 50`.
- **Writes fail while reads work**: reload for a fresh token. If mime or regisseur is down, an
  answer or a stop is refused with its error, and nothing is sent.
- **Nothing loads at all**: the address isn't reachable from your machine (are you on the
  tailnet?) or `webapp` isn't running.

While a tool is down an agent is not harmed: tickets and the bus keep running without the page.
