# Style guide (the start)

The direction is in [Look and feel](../docs/design/web-app.md#look-and-feel): a dark control room,
readable first. This file is the visual language as far as W1 has it; later views extend it and
don't invent their own. The tokens are code: `src/style/tokens.ts`, read by Tailwind and checked by
`npm test`.

## Colour

Surfaces, darkest first: `void` (page), `panel`, `raised`. Text: `fg`, `muted`. Every text colour,
the accents included, has at least **4.5:1** against every surface (tested, not assumed).

Each accent has **one meaning**, and is never the only signal: it comes with a glyph and a word.

| Accent | Means | Glyph and word |
|---|---|---|
| `human` (amber) | A question waits for the human: the strongest light | `?` question waiting |
| `blocked` (violet) | A blocked ticket or agent | `■` blocked |
| `refused` (red) | A security decision: a refusal, a failed check, a tool that's down | `✕` refused |
| `active` (cyan) | An agent working; links and focus | `●` active |
| `allowed` (green) | Allowed, a tool that's up | `✓` ok |

Two feed kinds have no accent, so they never compete with the above (they are `muted`, with a
glyph and a word): `fault` (`!` error), a fault on the way that regisseur usually retries, such as
a GitHub 502; and `told` (`›` told), the system telling an agent something (regisseur's
`not-ready` and `conflict`). `refused` is kept for what was refused: a message mime didn't accept,
and barre's refused connections.

The order of weight on a page: question, blocked, refused, active, the rest. Tickets are sorted
that way, and only the first two glow.

### Chart colours

Charts (Recharts, in `src/components/Charts.tsx`) take their colours from `chart` in
`src/style/tokens.ts`, not from anywhere else. Every one has at least **4.5:1** against every
surface (tested), and a series that is the same thing as an accent has the accent's colour. A chart
also never relies on colour: it has a legend that names each series, and its numbers as a table
under "Show as a table".

| Series | Colour | Used for |
|---|---|---|
| `agent` | `#4cc9f0` (the `active` accent) | agent time in the cycle |
| `human` | `#ffc247` (the `human` accent) | waiting for the human |
| `other` | `#9aa9bd` (`muted`) | the rest of the cycle: queue, blocked, idle |
| `done` | `#5ee38f` (the `allowed` accent) | tickets done |
| `blocked` | `#c9a0ff` (the `blocked` accent) | blocked reasons |
| `refused` | `#ff7088` (the `refused` accent) | refusals, mime's and barre's |
| `check` | `#ff9f6b` | failed ready-for-review: regisseur's check |
| `nudge` | `#f2d36b` | failed ready-for-review: the agent's nudge |
| `tokensIn`, `tokensOut`, `cacheWrite`, `cacheRead` | `#6ea8fe`, `#f49ad2`, `#7ee0cf`, `#b9c4d6` | the token split (stacked, in this order) |
| `turns` | `#8fd1ff` | turns |
| `budget` | `#e8eef6` | a budget's limit: a dashed line, never a bar |
| `grid` | `#2b3a50` | gridlines (not text) |

Charts don't animate: `isAnimationActive` is off on every mark and tooltip, so `prefers-reduced-motion`
changes nothing in them, and a refresh redraws in place. Amber and violet keep their meaning on
the dashboard (waiting for the human, blocked); a number that is out of reach is written
"unknown", never drawn as zero.

## Timeline

A ticket's timeline (`Timeline.tsx`) is a rail down the left with a row per event: the glyph on
the rail, the time in UTC, a few words, and who, why or the numbers under in `muted` `xs`. A new UTC
day is said above its first row. It uses the accents as above and adds none: a ticket going to
`blocked` is `■ blocked`; a failed check, a nudge and a conflict are `› told`; an error is `!
error` (and a failed turn the same). Everything else is quiet (`·`). Rows can't widen the column:
long text breaks anywhere. Rows arrive with `.arrive`, as in the feed.

## Type

System fonts only (nothing is fetched). A 1.2 scale from `xs` 0.75rem to `2xl` 1.73rem; body is
`base`, dense tables and feeds `sm`, metadata `xs`. Identifiers (tickets, VMs, ids) in mono.

## Surface and light

Layered panels (`.panel`), a faint grid and a soft light from above in the page background, from
CSS only. An element with something to say glows in its accent (`.glow` with `--glow`).

## Motion

Motion carries meaning, and motion that means nothing isn't added. In the feed and lists: a new row
arrives (`.arrive`), an active agent pulses (`.pulse`). On the graph's canvas, exactly these move,
and for these times:

| What | Moves how | Time |
|---|---|---|
| A message (mime) | a dot (4 px radius, `active`) along its edge, from its sender to its recipient, from the border of one box to the border of the other | 1 s |
| A refused message | the same dot in `refused`, which stops at 80 % of the way from its sender and **stays** as a `✕` disc (the mark of the 15 minutes) | 0.8 s, then still |
| A refusal of barre | the same, on the agent's egress edge (a connection barre allowed doesn't travel: it only counts) | 0.8 s, then still |
| A failed check | nothing travels: the `✕` disc is on the node | none |
| An edge's traffic | a soft `active` glow under the line, in three levels, that follows how much traffic it had just now and falls to nothing (half in 4 s); the line's weight follows the 10-minute count, as before | 4 s half-life |
| A node's change of state (a turn, waiting, a question, blocked) | the old shape and light fade out over the new | 0.3 s |
| A new agent | a ring that grows from its box and fades, where the node is (its place) | 0.45 s |
| A removed agent | its box fades | 0.45 s |

Nothing else moves: not the layout (a node keeps its place), not the counts (they change at once), not the page's first list (the agents it finds on opening don't "arrive"), not a hover or a selection. A node's light, once it has changed, is still.

**Reduced motion.** With `prefers-reduced-motion: reduce` every animation and transition is off, the
graph's too: a message only raises its edge's count, a refusal appears as its `✕` mark, a state
changes at once, a node appears and goes at once, and an edge has no glow. The page follows the
setting while it's open.

**Light on the machine.** At most 80 messages are in flight at once; past that the oldest dot is
dropped (the counts don't depend on dots). Nothing is drawn while the tab is hidden. The moving
things are on a layer of their own over the scene, so a frame of motion doesn't redraw the scene
(the scene is redrawn at most every 40 ms, when the lines changed). If frames are missed (under
about 28 fps over 2.5 s) the graph **draws flat**: no glow, no dots, no fades, counts only, and the
page says so above the drawing; it tries motion again after 15 s (then 30, 60, up to 4 min if it has
to fall back again) once flat frames are cheap.

## The graph

The home page (`/`), drawn on a canvas (`src/graphDraw.ts`) with the same accents and the same
rule: colour is never the only signal. The state of an agent is its **shape**, its **light** and a
**glyph with a word**; a node is `132 × 46` and says its ticket (in full when it fits, cut with … when not) and its state in two lines. The graph is laid out in CSS pixels, as wide as its container, and never scaled, so **no text on the canvas is under 11 px**: the places are a grid of as many columns as fit between the hubs (the hubs go in a row along the top under 640 px).

| State | Shape | Light | Glyph and word |
|---|---|---|---|
| question waiting | hexagon, pointing at the human | `human`, the strongest: a wide glow, a thick outline, a warm fill; stays until answered | `? 12m` (how long it has waited) |
| blocked | chamfered block | `blocked`, a glow, a thick outline | `■ blocked` |
| in a turn | pill | `active`, a soft glow, a cyan fill | `● turn` |
| waiting (between turns, or in review) | plain box | none: a `muted` outline | `○ waiting` |
| gone | plain box, dashed outline | none | `∅ gone` |

The humans and `system` are plain boxes with a `muted` outline; **barre** (the egress) is a box
with rounded lower corners, labelled `egress`. They have no state.

An **edge** is a mime channel (agent to `human`, agent to `system`) as a solid line, and an agent's
egress (to barre) as a dashed one. It is faint when quiet and heavier with its recent traffic. A
small label on it counts the messages of the last 10 minutes. A **refusal** (a mime message that
wasn't accepted, a connection barre refused) is `refused` on its edge: the line is red and the label
reads `✕ 3`; a **failed check** is a red `✕` disc on the node. A mark stays for 15 minutes. The
weight is in this order, which is also the order of "Needs you" and of the list: a question waiting,
a blocked ticket, a refusal. Each item there has its glyph and its word (`? question waiting`,
`■ blocked`, `✕ refused`).

The glows are drawn once as small sprites (ahead of the first frame) and copied under each node, not blurred per frame. The selected node or edge has a white outline; the keyboard's focus a dashed `active` outline. What moves is under [Motion](#motion).

An agent a line names that the graph hasn't been told about (a message from or to `worker:VM`, an
event with a `vm`) is drawn all the same, named by its VM id with `ticket unknown` under it (so two can be told apart), until a
line names the ticket. An agent that was removed isn't brought back by a late line.

## The time bar

Under the graph (under the list on a phone, full width), in a `.panel`. It is a slider (`role="slider"`,
`aria-valuetext` the moment in UTC or "Live") on a `void` track `40 px` high, a thin `line` rule through
it, and the `Live` button at its right end: `active` with a pulsing `●` when live. Not live, the moment
is `human`-coloured text with a `◷` ("Not live: 2026-11-29 14:03:22 UTC") and the thumb is a `fg` line
with a round head. Colour is never the only signal: the word is always there.

- Along the bar, the hours every 3 h UTC (the date at midnight) in `muted`. "Live" is the button alone while live.
- **Marks** within 14 px of each other are one, with a count, in the heaviest kind (question, blocked, refused). A mark is the glyph itself, in its accent, above the rule: `?` `human`, `■` `blocked`, `✕` `refused`
  (the same meanings as everywhere, from `MEANING`). They are `aria-hidden`; the list "Marks on the
  bar" (buttons: glyph, word, time, ticket, text) is what the keyboard and a screen reader use. A click
  within 7 px of one goes to 10 seconds before it.
- Play, Pause, the speeds (`aria-pressed`) and Go live are `.btn`s, and show only when not live; the
  speed is never shown when live.
- Keyboard: arrows step a minute (Shift ten), Page Up and Down an hour, Home the start, End live.
  The focus is the `active` outline.
- **Motion.** The bar has none: nothing slides or fades (the thumb jumps), so `prefers-reduced-motion`
  changes nothing in it. On the graph, nothing travels while the bar is dragged (`graph.still`):
  states just change, and the motion of [Motion](#motion) resumes when playback does.
- An agent whose ticket isn't known is drawn with its VM id as the name and `ticket unknown` under it
  (`muted`), then its state word: three lines in the node.

## Text from agents

Always text: no markup, no style from agent content, links only for `https:` URLs. On the graph's canvas a ticket or VM id is drawn with `fillText`, which has no markup, and the list beside the canvas is the same content as DOM text.
