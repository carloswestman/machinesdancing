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
| M1 | A worker on a local model | A ticket for a role with the second harness runs end to end: a VM, a turn through the model, a pull request, `ready-for-review`, a review's changes, merged by the human. Its tokens counted, its requests in barre's log, the server's key never in the VM, the server's other endpoints refused. |
| M2 | A lead on a local model | The same for a lead: a conversation in its room, a proposed ticket, a proposed review. |
| M3 | Side by side | The same small ticket run on both harnesses, the results and costs compared in the record. It measures models; it changes nothing in the platform. |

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

The leaning: a gateway, one narrow audited door. Whether the VM reaches it through barre with a path
rule or over vsock is then a detail. The concern it answers: an agent must not get a way to attack
the host or the model server.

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
