# Local models — notes

**Status: notes, not a design yet.** What we've worked out so far, kept so the design starts from it.
The spike is done (below). The direction is set: [the capability
first](#the-capability-first-a-role-on-a-local-model), any role on a local model as on Claude Code;
the design comes next.

## Why

The model API is the one thing that still leaves the owner's machines. A host with a GPU can serve
models (llama.cpp's server, OpenAI-compatible). How useful they are to agents is the open question:
models that fit one 32 GB GPU with good throughput and a large context may not be strong at
multi-step coding, but could do other work well.

## The spike, first

Give the same small set of tasks to two or three models that fit the GPU, through a harness in a VM,
and measure before building anything:

- **Tasks:** a past small coding ticket; an operator's read-only diagnosis from logs and status; a
  research question that needs searching and reading several pages; a review of a past pull request
  with a known flaw.
- **Models:** a mixture-of-experts model with few active parameters (fast, large context), a coding
  model of the same kind, and a dense model in the 14–32B range (slower, often steadier with tools).
- **Measured:** finishes or not, tool calls per task, tool-call errors, speed, and whether a human
  would accept the result.

The result says which roles a local model can hold. The expectation to test: decent at research and
operator work, weaker at multi-step coding.

## What the spike found (2026-12)

Run on one 32 GB GPU of an older generation, with fast memory but no matrix cores, through
llama.cpp, on nine current open models: a short quality battery, tool-calling, long-context
retrieval, speed at depth, and agent probes (tool calls, research with search, an operator's
diagnosis from logs, and three small coding tasks through an agent harness in a container).

- **Mixture-of-experts models with about 3B active parameters are the fit for such a card.** They
  write at 60–130 tokens a second, serve four agents at once, and hold 256k–1M tokens of context.
  Dense models of 27–31B know more but write at about 20 tokens a second and serve one user.
- **The expectation was wrong about coding, so far.** Every model probed passed the three small
  coding tasks without touching the tests. Larger tasks are untested and are the next question.
- **Roles.** Researcher: yes, for the best general MoE model (8 of 8, citing sources). Operator: yes
  for several (8 of 8 in 10–30 s). Reviewer: a dense model, inferred from the knowledge benchmarks
  (no review probe), at about a minute per answer. Coder: yes on small tasks.
- **No single model is best at everything.** A router with three is the recommendation: a general
  MoE model as the default, a faster one for tool loops and long documents, and a dense one for
  reviews and hard questions.
- **The harness matters as much as the model.** Models that think or search without stopping lose
  answers: the harness needs a tool budget, and to ask for a final answer when it runs out. Simple
  tools help. Research was limited more by the search engine's results than by the models.
- **Capacity.** Prompt caching is essential: without it the tenth turn of a conversation takes 8–10
  times longer to start. Agents with different long prompts taking turns evict each other's cache,
  and a returning agent pays the whole prefill again; keeping prompts in a RAM or disk cache is the
  next thing to measure.

What this changes: local models are worth designing for researcher and operator roles first, with
coding next once larger tasks are measured. The design starts from the door to the model, the
gateway's limits, and a harness with tool budgets.

## The capability first: a role on a local model

The aim is the **capability**: any role can run on a local model, started from a ticket the same way
a role runs on Claude Code today, with the same room, budget, parking, review and merge. What a given
model is good enough for is a separate question that changes as models do; the platform shouldn't
wait on it, or be shaped by today's answer. An instance decides per role which harness and model it
uses, and can move a role between them by changing its configuration.

Most of the shape already exists. A role names its `harness`, and harnesses are adapter files
(`harnesses/claude-code.toml`): how to start and continue a session, where the session id, the
result, failure and token counts are in the output, where skills go, which credentials barre sets,
and the environment ([architecture.md](../architecture.md#harnesses-plug-and-play)). A second
harness is a second adapter file, plus what the adapter can't say:

1. **An agent program that speaks an OpenAI-compatible API**, in the guest image, next to Claude
   Code: OpenCode first (the spike ran its coding probes through it). It must run one turn
   non-interactively with a prompt, print a machine-readable result with a session id, and resume a
   session; its adapter says where each is.
2. **The model, per role**: the instance says which model a role uses (`model = "..."` beside
   `harness`), passed to the program by the adapter.
3. **The door to the model** ([below](#the-door-to-the-model)): the VM reaches the model server
   only through barre, which sets the server's key. The server's other endpoints (loading models,
   slots, state) must not be reachable; the design decides between a small gateway that allows only
   chat completions and a barre path rule.
4. **A credential the host holds that isn't minted**: the server's key, installed on the home host
   like the Claude token and given to barre for the VM. Today's credentials are the Claude token and
   GitHub's minted tokens.
5. **Tool budgets in the harness**: the spike showed models that never stop searching or thinking.
   A limit on tool calls per turn, and a request for a final answer when it's reached, belong to the
   harness's configuration, not the platform's.

Not needed first: images per role (both programs fit in the one image), a router change, or a new
kind of role. Those wait for a need.

### Milestones

| | Goal | Done when |
|---|---|---|
| M1 | A worker on a local model (**done**, 1 January 2027, [below](#m1-drilled)) | A ticket for a role with the second harness runs end to end: a VM, a turn through the model, a pull request, `ready-for-review`, a review's changes, merged by the human. Its tokens counted, its requests in barre's log, the server's key never in the VM, the server's other endpoints refused. |
| M2 | A lead on a local model | The same for a lead: a conversation in its room, a proposed ticket, a proposed review. |
| M3 | Side by side | The same small ticket run on both harnesses, the results and costs compared in the record. It measures models; it changes nothing in the platform. |

## M1 in detail: a worker on a local model

A ticket for a role whose `harness` is a second agent program runs end to end on a model served on a
pool host. Four parts, each a ticket, then the drill.

### 1. The door: an endpoint in barre (built)

barre refuses a name that resolves to a private address, and sets a credential only for a public
name on 443, verified against the public certificate authorities
([barre.md](barre.md#what-barre-does-with-those-connections)). A model server on the pool's private
network is neither, so even a separate gateway would need barre to reach it. So the door is barre
itself, with one new thing: an **endpoint**, a private service the host's owner declares.

```toml
# /etc/barre/endpoints.toml, written by Ansible from the owner's inventory (never in this repo)
[endpoints.local-llm]
url = "http://10.0.0.7:8080"          # the model server (or its router), on the pool's network
allow = ["POST /v1/chat/completions", "GET /v1/models"]
max_request_kib = 1024
```

- **Declared by root, not resolved.** A VM reaches an endpoint by a reserved name
  (`local-llm.endpoint.internal`), which barre answers itself; no DNS answer can point a VM at a
  private address, so the rule against private destinations stands.
- **Only what's allowed.** barre terminates TLS as for credentialed names, reads each request, and
  forwards only a method and path on the endpoint's list; anything else is refused and logged. The
  server's model loading, slots and state are out of reach.
- **The key is set by barre**, as for every credential: the VM never holds it.
- **Upstream** is the endpoint's URL: plain HTTP on the pool's private network is accepted for a
  declared endpoint (it never crosses the internet), or HTTPS with the endpoint's own CA.
- **What differed when built** (details in [barre.md](barre.md#endpoints)): `barre allow` refuses a
  rule for an undeclared endpoint, or one without a credential, and a rule can't use a wildcard over
  `endpoint.internal`. Path prefixes refuse dot segments and encoded dots and slashes. `Host` is
  rewritten to the url's authority. An oversized body is a 413, not a 403. The file is re-read every
  half second and applies to open connections; `barre endpoints` lists the names. The Ansible
  variable is `barre_endpoints`, empty by default. The VM tests (`tests/vm.rs`) don't cover it:
  the endpoint tests run `intercept::carry` against a fake upstream (`tests/endpoints.rs`).
- **In the role's rules** the instance names the endpoint like any name:
  `local-llm.endpoint.internal@local-llm`. `regisseur check` refuses an endpoint name the host
  doesn't declare (it learns them from barre).

### 2. A credential the host holds (built)

Today the Claude token is installed once, and GitHub's tokens are minted per task. The model server's
key is the first that is neither: installed by the owner, the same for every VM that may use it.

- `scripts/install-credential INSTANCE NAME` reads the header line (`Authorization: Bearer …`) on
  standard input into the home host's credentials (root, 0600), like the Claude token. Never in git.
- `agent-credentials --static NAME...` gives each to barre for the VM, locally or on another host,
  when the VM starts and wakes. regisseur passes the names the role's rules use and never sees a
  value.
- regisseur warns of an instance whose rules name a credential that's neither built in nor
  installed, and an agent whose host lacks it doesn't start, with the reason on the ticket.

- **What differed when built:** `install-credential` takes the instance's name, and the host with
  `--host` or `MD_HOST`; it refuses a line that isn't `Name: value`, and the built-in names. The host
  side answers "is it installed" with `agent-credentials --check-static --instance I NAME...`
  (prints the missing names, exit 1), with a sudoers line per instance (the older catch-all
  `agent-credentials *` line covers it too). `--static NAME...` takes the names up to the next option and
  checks all before delivering any, so it goes before `--github`. Rules naming a credential
  that isn't installed are a **warning**, not a refusal to load (the instance loads on a
  laptop or before the owner has installed it): in `regisseur check` (when the host's tool is
  there) and in `instance`. The start is where it's enforced: the spawn is blocked (`spawn-failed`)
  with agent-credentials' message, after the VM started and before the agent ran. After a regisseur restart the
  refresh gives the credentials again, as it does for the Claude token.

### 3. The second harness (built)

An adapter file, `harnesses/opencode.toml`, beside Claude Code's, and OpenCode in the guest image,
pinned by version and checksum like Claude Code. The adapter format grows by what OpenCode needs and
Claude Code didn't, each optional:

- **`{model}`** in the start and continue commands, from the role's `model`.
- **Files written at spawn**, like skills: the program's configuration (its provider pointing at the
  endpoint's reserved name, a placeholder key, the model, a tool-call budget per turn).
- **Output as JSON lines**, if that's what its non-interactive mode prints: which line holds the
  session id, the result and the token counts.
- **Skills**: the directory it reads them from, if it reads Claude-style skills; otherwise the
  instructions name them, as the platform contract already does.

The ticket starts by running OpenCode's non-interactive mode in a VM against the endpoint and
writing down what it prints, resumes, and stores (a parked VM keeps its disk, so a session stored
there survives parking). The adapter follows from that.

### What OpenCode does, and what differed (parts 3 and 4, built)

Found by running OpenCode 1.19.6 (`opencode run`) against a stub OpenAI-compatible server (chat
completions, streamed), with a config like the one below.

- **A turn**: `opencode run --format json -m local/MODEL PROMPT`, in the agent's home; a resumed
  one adds `-s SESSION`. `local` is the provider's name in the config.
- **Output**: JSON lines on standard output, one event each: `step_start`, `text`, `tool_use`,
  `step_finish` (one per model call) and, on a failure, `error`. Every line has `sessionID`
  (`ses_…`). There's no final "result" event: the answer is the last `text` event's
  `part.text`. Tokens are on each `step_finish` (`part.tokens`: `input`, `output`, `reasoning`,
  `cache.write`, `cache.read`), so a turn's are summed over its steps; they're what the server's
  `usage` said, and a step rereads the whole conversation, so its input grows with the turn.
- **Failure**: an `error` event (`error.data.message`) and exit code 1. A server that can't be
  reached was tried again for about a minute first. An untrusted certificate is an `error` too.
- **Resume**: `-s SESSION`. Sessions are in `~/.local/share/opencode/opencode.db` (SQLite), so on
  the VM's disk and kept through parking; the session is the project's, and the project is the
  directory it ran in, so turns must run in the same directory (the runner's `cd`).
- **Provider**: from `~/.config/opencode/opencode.json` (or `OPENCODE_CONFIG`): a provider with
  `npm = "@ai-sdk/openai-compatible"` (bundled in the binary: it ran with the npm registry
  unreachable), `options.baseURL`, `options.apiKey`, and its `models`. The key is sent as
  `Authorization: Bearer` (barre replaces it). `OPENCODE_DISABLE_MODELS_FETCH=1` stops its fetch of
  a model list from the internet (it failed and went on; the first run in a fresh home once hung
  with it on), `OPENCODE_DISABLE_AUTOUPDATE=1` the update check.
- **Trust in barre's CA**: `NODE_EXTRA_CA_CERTS` works (its binary is Bun): without it, "unable to
  verify the first certificate"; with it, the request goes through over TLS to a private CA.
- **Skills**: it reads Claude-style skills from `~/.claude/skills` (the skill's description
  reached the model's request), so the adapter names the same directory as Claude Code's.
- **A limit per turn**: `agent.build.steps` in the config (model calls a turn). After it, OpenCode
  adds a "maximum steps reached" message telling the model to answer in text, and goes on asking. It
  didn't stop a stub that kept calling tools (a real model follows the message); `turn_minutes`
  remains the hard limit.
- **Tools**: it allows everything the config does (`"permission": "allow"`); the VM is the
  sandbox, as with Claude Code's `--dangerously-skip-permissions`.

What differed from the plan above: the adapter's `output = "lines"` with `result_on`, `error_on` and
`tokens_on` (an event whose pointer has a value), the files are `[[files]]` tables (`path`, `mode`,
`content`), `{endpoint}` in a file is the role's one endpoint name, and the file is written with a
`runuser -u agent -- sh -c` per file at spawn. `failed` is optional now (lines use `error_on`).
The instance refuses `model` for a harness that doesn't use it, and a role whose adapter writes
`{endpoint}` needs exactly one endpoint rule. **Not built:** `regisseur check` warning that the
endpoint isn't declared on the home host's barre: `barre endpoints` reads `/etc/barre/endpoints.toml`
(root, group `barre`), so asking needs a sudoers line and a new host call; left for later.

### 4. The role (built)

In the instance, a role like any other, with the harness, the model and the endpoint in its rules,
and no Anthropic name:

```toml
[roles.worker-local]
harness = "opencode"
model = "qwen4-35b-a3b"               # as the server names it
delivers = "pull-request"
repos = ["owner/repo"]
allow = ["local-llm.endpoint.internal@local-llm", "github.com@github-git", "api.github.com@github-api"]
```

A ticket picks it with `role: worker-local`. Its room, budget, parking, review and merge are a
worker's. `model` is required for a harness that takes one, and refused for one that doesn't.

### The drill (M1 done)

On a quiet instance, with the model server running on its pool host: a small ticket for
`worker-local` ends in a pull request the human merges, after one round of changes from a review.
Checked along the way: its turns and tokens counted; its requests in barre's log, every one to an
allowed path; a request to another path of the server refused; no key in the VM (`env`, its files);
an agent whose host lacks the credential not started, with the reason; the session resumed after the
VM parked and woke.

### Tickets, in order

1. barre endpoints (the file, the reserved names, the method and path allowlist, private upstream),
   with its Ansible role reading the owner's inventory.
2. Held credentials (`install-credential`, `agent-credentials --static`, regisseur's checks).
3. The adapter format's additions and `harnesses/opencode.toml`, OpenCode in the image, `model` in
   the instance.
4. The drill, on one instance; the owner starts the model server.


### M1, drilled

Done on 1 January 2027 with a real ticket: a one-line comment fix in the web app, on a `worker-local`
role (OpenCode 1.19.6, a 35B mixture-of-experts model with 3B active parameters, served by
llama.cpp on the pool's GPU host), in a VM on that host. What was checked:

- **The door.** OpenCode's config in the VM pointed at `local-llm.endpoint.internal`, with a
  placeholder key; the installed credential's value was nowhere in the VM. 24 chat completions went
  through barre (200); `GET /props`, `GET /tools` and `POST /tools` from inside the VM got barre's
  403; `GET /v1/models` was allowed.
- **The work.** Three turns: the first failed (below); the second made the change, opened the pull
  request and sent `ready-for-review` (148 s, 11,048 tokens); after a review asking for the comment
  to be re-wrapped, the third made it correctly (129 s, 8,260 tokens). The human merged it.
- **Parking.** The VM parked ten minutes into review, woke six seconds after the review arrived, and
  OpenCode resumed the same session (`-s`, the session id from before the stop).
- **Tokens** were counted on every turn from OpenCode's `step_finish` lines.

**What it found:** barre didn't reconnect when the model server closed an idle keep-alive
connection. Every later request on that VM connection got 502 until the client's connection
closed, which cost the first turn and 14 requests in all. It applies to every credentialed name, not
only endpoints; fixed separately. Not re-run live: a host without the credential refusing the start
(covered by regisseur's tests).

## Tools live in the harness, not on the model server

A model server can be given tools itself (web search, fetch). For agents it must have none: tools on
the server run outside barre, so an agent could have the model fetch any address for it and go around
egress control. Agents get a model endpoint without tools (another router, or a model's own server one
level below a router; all that's needed is a compatible API), and their tools live in the harness in
the VM, so every fetch goes through barre like any other egress. Simpler tools with fewer parameters,
which make a smaller model more effective, are kept, as the harness's tools.

## The door to the model

The VM needs no internet to reach it. What matters is how narrow the door is:

- **A barre rule to the server's private address**: barre makes the connection, so the VM never
  touches the network, but the whole server API becomes reachable, including endpoints that load or
  unload models and show its state.
- **A small gateway on the VM's host, reached over vsock** (the pattern mime uses): it allows only
  chat completions, adds the server's key, caps size and rate, and records token use. Nothing else on
  the server is reachable.

Decided for M1 ([below](#1-the-door-an-endpoint-in-barre)): the door is barre, with a declared
endpoint that allows only the model API's paths. A separate gateway would sit on a private address
too, so barre would need the same change to reach it. The concern it answers: an agent must not get
a way to attack the host or the model server.

## Harness and configuration

- A second harness that speaks an OpenAI-compatible API (OpenCode is the first candidate), in the
  guest image, and its adapter in regisseur (start a turn, resume a session, read the outcome, the
  credentials it needs).
- A role names its harness and model in the instance.

## Images per role

A role names its image, built from a shared base plus that role's tools: not one image with every
tool for every role, and not an image per ticket (the combinations and caches would multiply). Work
that needs other tools is another role (`worker-ruby`, `worker-rust`), and a ticket picks its role.
Two instances' leads already differ by instance: each instance defines its own roles and images.

## Capacity on the GPU host

One GPU serves agents, the owner's own use, and anything else it runs (an image mode may stop the
model server). How many requests run at once, and what a turn does when the model is busy or swapped
out, are design questions.

## Agents that work for the owner

Beyond coding: an instance whose roles do things for the owner (a researcher, an operator) and deliver
messages and files rather than pull requests, with recurring work from a **scheduler** ("every Monday,
research X and report"; schedules are among the designs waiting in [build-order.md](../build-order.md)).
Designed after the spike, which says which of those roles a local model can hold.

## Open questions

1. ~~Which models, and which roles each can hold.~~ Answered by the spike, for small tasks; larger
   coding tasks and a review probe are still to measure.
2. The gateway: through barre or over vsock; its limits; how token use is recorded and shown.
3. Capacity: concurrency on one GPU, and turns when the model is busy or unavailable.
4. Other harnesses besides OpenCode, and other models as they appear.
5. The owner's instance for non-coding agents. (The scheduler's shape is designed:
   [schedules.md](schedules.md).)
6. Which agent program for the second harness: OpenCode first; what its non-interactive mode
   prints, and whether its sessions resume across VM parking.
