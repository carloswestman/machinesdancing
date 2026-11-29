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
