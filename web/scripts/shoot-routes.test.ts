import test from "node:test";
import assert from "node:assert/strict";
import { answer, isStream } from "./shoot-routes.ts";

test("files are not answered", () => {
  assert.equal(answer("/index.html", ""), null);
  assert.equal(answer("/", "", {}), null);
});

test("a fixture answers by path and query, then by path", () => {
  const fx = { "/api/tickets?finished=20": { tickets: [{ ticket: "a" }] }, "/api/metrics": { x: 1 } };
  assert.deepEqual(answer("/api/tickets", "?finished=20", fx), { status: 200, body: { tickets: [{ ticket: "a" }] } });
  assert.deepEqual(answer("/api/metrics", "?range=day", fx), { status: 200, body: { x: 1 } });
});

test("a fixture's missing path is a 404 that says which", () => {
  const r = answer("/api/egress", "?vm=1", {});
  assert.equal(r?.status, 404);
  assert.match(JSON.stringify(r?.body), /\/api\/egress\?vm=1/);
});

test("a fixture key is not looked up through the prototype", () => {
  assert.equal(answer("/api/constructor", "", {})?.status, 404);
  assert.equal(answer("/api/hasOwnProperty", "", {})?.status, 404);
});

test("without a fixture: the generated day, moved to the day asked, and no tickets", () => {
  const h = answer("/api/history", "?day=2026-03-02");
  const b = h?.body as { day: string; count: number; lines: { event: { at?: string } }[]; barre: { lines: unknown[] } };
  assert.equal(h?.status, 200);
  assert.equal(b.day, "2026-03-02");
  assert.ok(b.count > 0 && b.lines.length > 0 && b.barre.lines.length > 0);
  assert.match(String(b.lines[0].event.at), /^2026-03-02/);
  assert.deepEqual(answer("/api/tickets", "?finished=20")?.body, { tickets: [] });
  assert.equal(answer("/api/metrics", "")?.status, 404);
});

test("streams are told apart", () => {
  assert.ok(isStream("/api/stream"));
  assert.ok(isStream("/api/egress/stream"));
  assert.ok(!isStream("/api/history"));
  assert.ok(!isStream("/stream"));
});

import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs, serveStatic, USAGE } from "./shoot-routes.ts";

const dist = mkdtempSync(join(tmpdir(), "dist-"));
mkdirSync(join(dist, "assets"));
writeFileSync(join(dist, "index.html"), "<html>app</html>");
writeFileSync(join(dist, "assets", "x.js"), "1");

test("static files get the type of the file sent", () => {
  assert.equal(serveStatic(dist, "/").type, "text/html");
  assert.equal(serveStatic(dist, "/").body?.toString(), "<html>app</html>");
  assert.equal(serveStatic(dist, "/tickets").type, "text/html");
  assert.equal(serveStatic(dist, "/assets/x.js").type, "text/javascript");
  assert.equal(serveStatic(dist, "/assets/missing.js").status, 404);
});

test("a path with .. is refused", () => {
  assert.equal(serveStatic(dist, "/../etc/passwd").status, 400);
  assert.equal(serveStatic(dist, "/assets/../../x").status, 400);
  assert.equal(serveStatic(dist, "/%2e%2e/x").status, 400);
});

test("arguments: known ones parse, unknown are refused with the usage", () => {
  const o = parseArgs(["/", "--widths", "1280,390", "--viewport-only"]);
  assert.deepEqual([o.target, o.widths, o.fullPage], ["/", [1280, 390], false]);
  assert.throws(() => parseArgs(["/", "1280"]), (e: Error) => e.message.includes(USAGE) && e.message.includes("1280"));
  assert.throws(() => parseArgs(["/", "--width", "1280"]), /unknown option --width/);
  assert.throws(() => parseArgs(["/", "--widths"]), /needs a value/);
  assert.throws(() => parseArgs(["tickets"]), /PATH/);
});
