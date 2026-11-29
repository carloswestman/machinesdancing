import test, { before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";

type R = (which: "tickets" | "down" | "chat" | "feed", data?: unknown) => string;
let render: R;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-render-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    esbuild: { jsx: "automatic" },
    build: {
      ssr: join(root, "src/render.tsx"),
      outDir: out,
      emptyOutDir: true,
      rollupOptions: { output: { entryFileNames: "render.mjs", format: "es" } },
    },
    ssr: { noExternal: true },
  });
  render = (await import(join(out, "render.mjs"))).render;
});

const hostile = '<img src=x onerror=alert(1)><script>alert(1)</script>';

test("tickets show state, agent, turns, tokens and pull request; a question waiting leads", () => {
  const html = render("tickets", {
    tickets: [
      { ticket: "quiet", state: "queued", title: "later" },
      {
        ticket: "asks",
        state: "in-flight",
        title: hostile,
        pull_request: "https://github.com/o/r/pull/3",
        agents: [{ role: "worker", vm: "vm1", status: "active", turns: 3, tokens: 1234, in_turn: false, budget: { turns: 10, tokens: 5000 }, waiting_for_answer: "Q1" }],
      },
      { ticket: "pr-js", state: "review", pull_request: "javascript:alert(1)" },
    ],
    slots: { max: 2, used: 1 },
  });
  assert.ok(html.indexOf("asks") < html.indexOf("quiet"));
  for (const s of ["question waiting", "turns", "1,234", "5,000", 'href="https://github.com/o/r/pull/3"']) assert.ok(html.includes(s), s);
  assert.ok(!html.includes('href="javascript:'));
  assert.ok(!html.includes("<img") && !html.includes("<script"), "agent text is escaped");
});

test("a tool that is down is shown as down", () => {
  assert.match(render("down"), /regisseur is down/);
});

test("a conversation shows refs, open questions and refusals, as text", () => {
  const html = render("chat", [
    { id: "1", at: "2026-11-28T10:00:00Z", from: "vm1", to: "human", type: "question", refs: ["https://github.com/o/r/pull/3", "javascript:x"], body: { text: hostile } },
    { id: "2", from: "vm1", to: "system", type: "finding", outcome: "rejected", reason: "no source", body: { text: "x" } },
  ]);
  assert.match(html, /waiting for an answer/);
  assert.match(html, /refused: no source/);
  assert.ok(html.includes('href="https://github.com/o/r/pull/3"'));
  assert.ok(!html.includes('href="javascript:'));
  assert.ok(!html.includes("<img"));
});

test("the feed marks a refusal with a word, not only a colour", () => {
  assert.match(render("feed", [{ key: "k", source: "mime", text: "a → b: x", kind: "refused" }]), /refused/);
});
