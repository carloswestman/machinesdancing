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

Motion carries meaning: a new row arrives (`.arrive`), an active agent pulses (`.pulse`). Nothing
else moves. With `prefers-reduced-motion: reduce` every animation and transition is off and state
changes are plain. The graph's travelling messages (W4) follow the same rule.

## Text from agents

Always text: no markup, no style from agent content, links only for `https:` URLs.
