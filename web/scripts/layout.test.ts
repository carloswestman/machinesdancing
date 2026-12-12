import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";

// In a browser (needs `npm run build` and $CHROMIUM; skipped without them): going back in time and then Go live leaves the nav at the
// same y at 1280 and 390 wide, and the "Not live" notice overlaps none of the time bar's controls.
const can = !!process.env.CHROMIUM && existsSync(new URL("../dist/index.html", import.meta.url));
test("going back in time and Go live moves nothing, and the notice covers no control", { skip: !can && "needs a build and $CHROMIUM", timeout: 120000 }, () => {
  const out = execFileSync(process.execPath, [new URL("../spike/nav-steady.mjs", import.meta.url).pathname], { encoding: "utf8" });
  const rows = out.trim().split("\n").map((l) => JSON.parse(l));
  assert.equal(rows.length, 2);
  for (const r of rows) assert.ok(r.ok, JSON.stringify(r));
});
