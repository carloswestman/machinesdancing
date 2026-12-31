// The conversation view's thread, rendered: events among messages in the timeline's own words, a proposal once, words for headers.
import test, { before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";

type R = (which: "chat" | "timeline", data?: unknown) => string;
let render: R;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-conv-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "src/render.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "render.mjs", format: "es" } } },
    ssr: { noExternal: true },
  });
  render = (await import(join(out, "render.mjs"))).render;
});

const events = [
  { event: "ticket.state", to: "queued", at: "2026-12-20T09:59:00Z", by: "human", via: "viewer" },
  { event: "turn.started", turn: 1, vm: "v", at: "2026-12-20T10:01:00Z" },
  { event: "turn.ended", turn: 1, vm: "v", seconds: 120, at: "2026-12-20T10:03:00Z" },
  { event: "agent.blocked", vm: "v", reason: "out of turns", at: "2026-12-20T10:20:00Z" },
];
const messages = [
  { id: "m1", at: "2026-12-20T10:00:00Z", from: "system", to: "worker:v", type: "task", body: { text: "Do the thing" } },
  { id: "m2", at: "2026-12-20T10:10:00Z", from: "system", to: "worker:v", type: "not-ready", body: { reason: "the head moved" } },
  { id: "m3", at: "2026-12-20T10:12:00Z", from: "lead:ab", to: "room:ticket:t1", type: "propose-review", body: { verdict: "approve", text: "Looks right. Reviewed commit abc1234.", pull_request: "https://github.com/a/b/pull/7" } },
  { id: "m4", at: "2026-12-20T10:13:00Z", from: "human", to: "room:ticket:t1", type: "note", body: { text: "thanks" } },
];

test("the thread has the events among the messages in time order, in the timeline's words", () => {
  const html = render("chat", { messages, events, ticket: "t1", types: {} });
  const at = (s: string) => html.indexOf(s);
  const order = ["created as queued", "Do the thing", "turn 1 · 2m", "the head moved", "agent blocked"].map(at);
  assert.ok(order.every((i) => i >= 0), JSON.stringify(order));
  assert.deepEqual(order, [...order].sort((a, b) => a - b));
  // The same function words an event in the timeline.
  const tl = render("timeline", { events, now: Date.parse("2026-12-20T11:00:00Z") });
  for (const w of ["created as queued", "turn 1 · 2m", "agent blocked"]) assert.ok(tl.includes(w), w);
  assert.ok(!/agent\.blocked|\? →|2m 0s/.test(html + tl));
});

test("a not-ready reason is text, not JSON", () => {
  const html = render("chat", { messages, types: {} });
  assert.ok(html.includes("the head moved") && !html.includes("&quot;reason&quot;") && !html.includes('"reason"'));
});

test("a proposed review is its card once, with no raw bubble", () => {
  const html = render("chat", { messages, ticket: "t1", types: {} });
  assert.equal(html.split("Copy and open the pull request").length - 1, 1);
  assert.equal(html.split("Looks right.").length - 1, 1);
  assert.ok(!html.includes("propose-review"));
});

test("headers say who in words, no room address, and the chips are words", () => {
  const html = render("chat", { messages, ticket: "t1", types: {} });
  assert.ok(!html.includes("room:ticket"), "no room address");
  assert.ok(!html.includes("worker:v") && !html.includes("lead:ab"), "no VM id");
  for (const w of ["your note", "not ready", "system", "you"]) assert.ok(html.includes(w), w);
});
