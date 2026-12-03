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
| A message's trail | behind its dot, four short strokes of `active` (`refused` for a refused one) at 55, 38, 22 and 10 % opacity, about 0.2 s of the way; a refused message's trail stays where it stopped and fades | the message's, then 0.2 s |
| What needs the human | a ring in its state's accent that swells 3 to 9 px and fades, on the layer over the scene: a question (period 2.4 s, strength 0.9), blocked (3.2 s, 0.55), a refusal (4.2 s, 0.3) | repeating, slowly |
| The camera | eased in and out, over 0.65 s (0.22 s for a key) | see [The frame and the camera](#the-frame-and-the-camera) |

Nothing else moves: not the page (see [The frame and the camera](#the-frame-and-the-camera)), not the layout (a node keeps its place), not the counts (they change at once), not the page's first list (the agents it finds on opening don't "arrive"), not a hover or a selection. A node's light, once it has changed, is still.

**Reduced motion.** With `prefers-reduced-motion: reduce` every animation and transition is off, the
graph's too: a message only raises its edge's count (**no trail**), a refusal appears as its `✕` mark, a state
changes at once, a node appears and goes at once, and an edge has no glow; the **camera jumps** (no easing), **nothing pulses** and **the background grid doesn't move at its own pace** (it is fixed to the graph). What is still, stays: the glow and the shadow under a node, which are depth and not motion. The page follows the
setting while it's open.

**Light on the machine.** At most 80 messages are in flight at once; past that the oldest dot is
dropped (the counts don't depend on dots). Nothing is drawn while the tab is hidden. The moving
things are on a layer of their own over the scene, so a frame of motion doesn't redraw the scene
(the scene is redrawn at most every 40 ms, when the lines changed). If frames are missed (under
about 28 fps over 2.5 s: frames of the camera moving count, a pulse alone doesn't) the graph **draws flat**. Before that, under about 54 fps (a mean frame over 18.5 ms) it goes **lite**: no trails and no pulse, the first things the cinematic touches cost; it tries them again after 30 s. Flat has no glow, no dots, no fades, counts only, the camera jumps, and the
page says so above the drawing; it tries motion again after 15 s (then 30, 60, up to 4 min if it has
to fall back again) once flat frames are cheap.

## The graph

The home page (`/`), drawn on a canvas (`src/graphDraw.ts`) with the same accents and the same
rule: colour is never the only signal. The state of an agent is its **shape**, its **light** and a
**glyph with a word**; a node is `132 × 46` at 100% and says its ticket (in full when it fits, cut with … when not) and its state in two lines. The graph is laid out in CSS pixels, as wide as its frame, and drawn at the camera's zoom every frame (never a stretched bitmap), so **no text on the canvas is under 11 px at any zoom**: the places are a grid whose **columns are chosen from the number of agents and the shape of the frame**, so that Fit fills the frame (the zoom Fit gives is the best over the column counts); the hubs are around the grid's edges (human left, system right, barre over it; in a row along the top under 640 px). The columns change only when another count makes Fit 15% bigger (so they don't flip back and forth), every agent keeps its order (its place number), and agents and hubs ease to their new places over 0.6 s (they jump with reduced motion, and when lines are applied in bulk, as a seek does).

**Detail follows zoom.** Below 50 % an agent is a **dot** (5 px, 7 px for a question) in its state's colour, with a soft halo and its glyph beside it (`?` `■` `✕`) when it needs the human; from 50 % to 95 % it is its shape with its **name** alone, 11 px, in a box that shrinks with the zoom; from 95 % the **whole node** as above. The thresholds are about readability: a name needs a box of about 66 px (50 %), and the node's text is 11 px from 95 % up. Count labels on the lines go with the dots (they are left off below 50 %, except a refusal's). The hubs never get smaller than 70 % of their size.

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

**Depth.** Every node has a soft dark shadow below it and the states that want you have their light as well, the strongest for a question (shadow 18, light 26), then blocked (14, 12), in a turn (11, 6), waiting (9) and gone (5). The background grid is a `line` grid at 35 % that moves at half the pace of the nodes when the camera pans (parallax), and has half the zoom's pull, so it reads as further away; with reduced motion it is fixed to the graph. The glows and shadows are drawn once as small sprites (ahead of the first frame, a size for each zoom band) and copied under each node, not blurred per frame; they are the one thing scaled, and they have no edge to blur. The selected node or edge has a white outline; the keyboard's focus a dashed `active` outline. What moves is under [Motion](#motion).

An agent a line names that the graph hasn't been told about (a message from or to `worker:VM`, an
event with a `vm`) is drawn all the same, named by its VM id with `ticket unknown` under it (so two can be told apart), until a
line names the ticket. An agent that was removed isn't brought back by a late line.

## The frame and the camera

**The frame** is the graph's window: full width of its column, `clamp(420px, 62vh, 760px)` high, a
`.panel` border, and it **never changes size with what is in it**: not with the agents, not with a
refusal, not with the zoom. The page above it is one line of fixed height (the counts of what needs
you: `? 2 questions · ■ 1 blocked · ✕ 3 refusals`, each a button that opens the list at that kind,
or `Nothing needs you`), and under it, attached to its bottom edge like a video player's controls
and the same height live or in a replay, the time bar. The side panel is `sticky` with its own
scroll; with nothing selected it holds **Needs you** (the list, in its order and weights), and a
selection's detail has a `← Needs you` button (Escape does the same). On a phone the list is
under the counts line in a box `14 rem` high that scrolls. Nothing on the page moves while a day
replays; `spike/measure.mjs --steady` records the rectangles to show it.

**The camera** is `{x, y, zoom}` (`src/camera.ts`), kept for as long as the page is open. Zoom is
8 % to 200 %: 8 % holds 140 tickets even in one narrow column (`MIN_ZOOM`, `MAX_ZOOM`).

| | Does |
|---|---|
| Drag | pans, once the pointer has moved 4 px (before that it is a click, which selects) |
| Pinch; Ctrl or ⌘ and the wheel | zoom at the pointer. A plain wheel scrolls the page: the graph never traps it |
| `+` `-` | zoom in steps of 25 % at the middle of the frame |
| `0`, the **Fit** button | everything in the frame, 100 % at most, 50 % at least: when more than that is there, the top of it (the agents that need the human are placed first), and the edge markers say what's beyond |
| Shift and the arrows | pan 80 px. The arrows alone move the keyboard's focus between the nodes, as they did; a focused node that isn't in the frame is brought into it |
| **Follow** | eases the camera toward the agents the latest lines name (or the one that needs you most), when they leave the middle of the frame. Off by default live, on by default in a replay. A pan or zoom of yours turns it off; **Fit** turns the page's default back on |
| `+12 below` (also above, left, right) | a marker on the frame's edge for the agents beyond it, at the current zoom; a click eases the camera to the one that needs you most there, else the nearest |
| Selecting something out of view (from Needs you, the list or the keys) | eases the camera to it |

The zoom is shown (`100%`) between the buttons, top right of the frame, on a `void` plate at 70 %.
The camera is drawn at its own scale on every frame: shapes, lines and text are vector, so they are
crisp at every zoom, and hit testing follows the camera (a dot is a 10 px target). Everything that
moves it eases in and out over 0.65 s and never cuts, except with reduced motion, when it jumps.

## The time bar

Attached under the graph's frame (see above; under the list on a phone, full width), in a `.panel` with no top corners. It is a slider (`role="slider"`,
`aria-valuetext` the moment in UTC or "Live") on a `void` track `48 px` high, a thin `line` rule through
it, and under it a row, **always `36 px` high**, with Play, Pause and the speeds (not live only), the moment at its right (`◷ 2026-11-29 14:03:22` in `human` when not live, "Drag the bar to go back" when live) and the `Live` button: `active` with a pulsing `●` when live. Everything else the bar says (what the bar does, the day, errors, the marks' list) is under that row, and may grow.
Not live, the playhead is a `fg` line with a round head. Colour is never the only signal: the word is always there.

- Along the bar, the hours every 3 h UTC (the date at midnight) in `muted`. "Live" is the button alone while live.
- **The trend** (how many agents were present) is a filled area along the bottom of the track, under a soft
  top edge, behind everything: the rule, the hours, the marks, the playhead and the thumb stay on top as
  before. It is inside the same `48 px` (the bar doesn't grow) and at its peak reaches `65 %` of it. One
  neutral tone: `muted` at `14 %` opacity, and the part before the playhead drawn over it once more, so a
  little stronger (never an accent: those are the marks'). The highest count of the window shown (the last
  24 hours, or the day picked) is the full height, zero the bottom; a window with no agents has no curve.
  It is made of columns `4 px` wide, each the mean of the minutes under it, smoothed over three (about
  12 px), so a count that changes for a second shows but doesn't spike it. No motion: it doesn't ease in;
  live, it grows as lines come, at most four times a second. `aria-hidden`: the words are "Up to N agents at
  once." in `muted` under the row, with the day's other text.
- **Marks** within 14 px of each other are one, with a count, in the heaviest kind (question, blocked, refused). A mark is the glyph itself, in its accent, above the rule: `?` `human`, `■` `blocked`, `✕` `refused`
  (the same meanings as everywhere, from `MEANING`). They are `aria-hidden`; the list "Marks on the
  bar" (buttons: glyph, word, time, ticket, text) is what the keyboard and a screen reader use. A click
  within 7 px of one goes to 10 seconds before it.
- Play, Pause, the speeds (`aria-pressed`) and Go live are `.btn`s, and show only when not live (the row keeps its height); the
  speed is never shown when live.
- Keyboard: arrows step a minute (Shift ten), Page Up and Down an hour, Home the start, End live.
  The focus is the `active` outline.
- **Motion.** The playhead glides and nothing else in the bar moves. While playing, its position (and the
  edge of the trend before it) is computed from the playback clock on every animation frame and set as a
  transform on that element alone, not through a React render, so it is in proportion to time at any speed.
  Paused it is still; dragged it follows the pointer. Its position is information, so it keeps moving under
  `prefers-reduced-motion`; nothing else slides or fades (marks, trend, thumb on a click jump). On the graph, nothing travels while the bar is dragged (`graph.still`):
  states just change, and the motion of [Motion](#motion) resumes when playback does.
- An agent whose ticket isn't known is drawn with its VM id as the name and `ticket unknown` under it
  (`muted`), then its state word: three lines in the node.

## The ticket form

The New ticket form (`NewTicket.tsx`) is a `panel` in the tickets view, built of what exists: labelled inputs on `raised` with a `line` border, `btn` and `btn-danger`, `panel`. Two things are new:

- **A problem beside its field**: a line of `text-refused` under the input, with the `✕` glyph and the words, never only the colour; the input has `aria-invalid`. Problems appear after the first Save or Queue, then follow the fields.
- **The preview**: the text read as Markdown (`markdown.tsx`) in a bordered box beside the text box from `md` up (768px); below that, a *Text* / *Preview* pair of toggle buttons (`aria-pressed`) shows one at a time. The ticket as it will be written is monospace in `raised`, wrapped.

The preview is built as elements, not HTML, so it keeps the rule below: links only for `https:`.

## Text from agents

Always text: no markup, no style from agent content, links only for `https:` URLs. On the graph's canvas a ticket or VM id is drawn with `fillText`, which has no markup, and the list beside the canvas is the same content as DOM text.

## Controls

The time bar's controls are those of a video player, calm and in the same dark look. Play and the
speed pill share one height (`h-8`) and radius, and Play's glyph (▶ and ❚❚) sits in a fixed-width
box, so the bar's row never changes size; the word stays as its `aria-label`.

Both menus (the speed list and the day calendar) are one component, `Popover`
(`src/components/Popover.tsx`): the `raised` surface, a border in `line`, rounded, a soft shadow,
opening above its control with a 120 ms fade and a slight rise (none under
`prefers-reduced-motion`). They follow the menu-button pattern: Enter, Space or Down opens, arrows
move, Enter picks, Esc closes and gives focus back to the control, a press outside closes. Meanings
are `muted`; the current choice, and focus, are `active`. No native `<select>` or date input: they
can't be styled to match. Dates are written `Mon 30 Nov` (the year only when it isn't this year),
never `yyyy-mm-dd`. No new colours.

## Rendered Markdown

Rendered Markdown (the draft's reading view and the editor's Preview, nowhere else) is set as an
article: the `prose prose-invert` classes of `@tailwindcss/typography` on the container, with its
colours and sizes in `tailwind.config.ts` from the tokens, not the plugin's grays. Body 16 px, line
height 1.65, 0.75 em between paragraphs, text in `body` (a softened `fg`), bold and headings in
`fg`, markers and quote borders in `muted`/`line`; headings are real `h2`–`h4`. Chat bubbles and
the cards' two lines keep their UI sizing.
