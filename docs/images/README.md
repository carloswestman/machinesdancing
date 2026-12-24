# Images

The README's screenshots, of the web app with made-up data only: never take them from a real
instance, whose tickets and repos are private.

| Image | Data |
|---|---|
| `graph.png` | The generated day's replay (`web/scripts/generate-day.ts`), at 14:00 |
| `egress/*.png` | `web/scripts/egress-lines.ts`, made-up lines of two agents; `EGRESS_SHOTS=DIR node --test scripts/egress-table.test.ts` takes them |
| `tickets.png`, `question.png` | `web/scripts/readme-fixture.json`, a made-up team |
| `instances.png` | `web/scripts/two-instances-fixture.json`, the same made-up team under two made-up instances, `acme` and `labs` (`node scripts/shoot.mjs /i/acme/tickets --widths 1440 --fixture scripts/two-instances-fixture.json --wait 2500 --viewport-only`) |

To take them again, from `web/`, after `npm run build`, with `CHROMIUM` set to a headless
Chromium (`playwright-core` drives it; it downloads nothing):

```bash
node scripts/shoot.mjs "/?replay=generated&from=14&speed=60&tickets=12" --widths 1440 --wait 6000 --viewport-only --out ../docs/images/new
node scripts/shoot.mjs /tickets --widths 1440 --fixture scripts/readme-fixture.json --wait 2500 --viewport-only --out ../docs/images/new
node scripts/shoot.mjs /tickets/dark-mode --widths 1440 --fixture scripts/readme-fixture.json --wait 2500 --viewport-only --out ../docs/images/new
```

Look at each before replacing the old ones.

## The icon

`icon.svg` is the project's mark: "md" in a rounded square, in the web app's colors, drawn as
strokes so it needs no font. The web app uses it as its tab icon (`web/public/favicon.svg`, and
`web/public/apple-touch-icon.png` at 180 px for phones). `avatar-800.png` is the same mark at
800 × 800, for profile pictures. To render a PNG again, open `icon.svg` in a browser at the size
you need and take a screenshot, or use any SVG renderer.
