---
name: seeing-a-page
description: Look at the web app (web/ in machinesdancing) as a browser shows it, from inside this VM - screenshots of a page at desktop and phone widths, and the frame-rate script. Use it to check a front-end change before asking for review, or when reviewing one.
---

# Seeing a page

This VM can't reach the live web app (the network lets out only the names your role allows), but
it has a headless Chromium: `$CHROMIUM`, set for you. Nothing is downloaded at run time.

In the repo's `web/` directory:

```bash
npm ci                                   # once; brings in playwright-core, which drives $CHROMIUM
npm run build                            # the page is web/dist
node scripts/shoot.mjs /tickets          # writes shots/tickets-1280.png and shots/tickets-390.png
```

Then read the PNGs (open the files; you can see images). Options: `--widths 1280,390,768`,
`--out DIR`, `--wait MS` (how long the page settles before the shot), `--viewport-only`.
The path can carry a query: `node scripts/shoot.mjs '/?replay=generated&tickets=60'`.

The page's `/api/*` calls are answered by the script, not by a server. Give it a JSON file keyed by
request to put data on the page, for example the tickets list:

```json
{ "/api/tickets": { "tickets": [{ "ticket": "demo", "title": "A ticket", "state": "in-flight" }] } }
```

A key is `"/api/tickets?finished=20"` (exactly as the page asks) or `"/api/tickets"` (any query); a
path with no key is a 404, which the page shows as its error state. `scripts/shoot-routes.ts` is
the rule. Without `--fixture FILE` the replay's generated day answers `/api/history`, and
`/api/tickets` is empty. The live streams are left pending, so the header shows the app as connected.

Say what you looked at: these are **this VM's renders, with the image's fonts** (DejaVu Sans, Liberation), not
the human's browser. Spacing and wrapping are good evidence; exact glyph shapes are not.

The screenshots are for your own eyes: **don't commit them**, to the ticket's branch or anywhere
else, and don't send them. Say in words, in the pull request or your review, what you saw at each
width and what you couldn't check. `web/shots/`, the default `--out`, is ignored by git; with
another `--out`, put it outside the repo (`--out /tmp/shots`).

## Frame rates

`node spike/measure.mjs --steady` (and `--app`, `--seek`; the file's header says what each does)
prints numbers measured in this VM. Compare before and after **on the same VM**, with the change
stashed or on another worktree; don't compare with a laptop's numbers, and say where they were taken.
