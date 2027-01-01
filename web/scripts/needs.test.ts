// The conversation's right pane in a DOM (jsdom): its order, Needs you (only this conversation's open requests, click to jump,
// Dismiss on proposals only), and a ticket read full-window.
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";

const dom = new JSDOM("<!doctype html><body><div id=root></div></body>", { pretendToBeVisual: true, url: "http://localhost/i/a/messages/lead-1" });
for (const k of ["window", "document", "navigator", "HTMLElement", "HTMLTextAreaElement", "HTMLInputElement", "Node", "KeyboardEvent", "MutationObserver", "MouseEvent", "location", "history", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame"]) {
  Object.defineProperty(globalThis, k, { value: (dom.window as never as Record<string, unknown>)[k], configurable: true, writable: true });
}
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
const win = dom.window as unknown as Window & typeof globalThis;

type Mount = { unmount: () => void; rerender: (p: unknown) => void };
type Mod = { act: (f: () => void | Promise<void>) => Promise<void> | void; mount: (which: "conv" | "read", props: unknown) => Mount };
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-needs-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/needs.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
    ssr: { noExternal: true },
  });
  const Real = globalThis.MessageChannel;
  globalThis.MessageChannel = class extends Real {
    constructor() {
      super();
      channels.push(this);
    }
  };
  m = await import(join(out, "h.mjs"));
});

const channels: MessageChannel[] = [];
after(() => {
  for (const c of channels) {
    c.port1.close();
    c.port2.close();
  }
  dom.window.close();
});

const scrolled: string[] = [];
(win.HTMLElement.prototype as { scrollIntoView: () => void }).scrollIntoView = function (this: HTMLElement) {
  scrolled.push(this.dataset.msg ?? "?");
};

const PR = "https://github.com/o/r/pull/3";
const agent = { role: "lead", vm: "vL", status: "active", turns: 3, tokens: 1200, in_turn: false, budget: { turns: 60, tokens: 10_000_000 }, waiting_for_answer: "01Q" };
const lead = { ticket: "lead-1", title: "Zoom", state: "in-flight", role: "lead", agents: [agent] } as never;
const worker = { ticket: "w-1", state: "review", pull_request: PR } as never;
const draft = { ticket: "new-1", title: "Add a thing", state: "draft" } as never;
const messages = [
  { id: "01Q", at: "2026-12-04T10:00:00Z", from: "lead:vL", to: "room:ticket:lead-1", type: "question", body: { text: "Which way should the zoom go?" } },
  { id: "01R", at: "2026-12-04T10:05:00Z", from: "lead:vL", to: "room:ticket:lead-1", type: "propose-review", body: { pull_request: PR, commit: "a1b2c3d4e5f6", verdict: "changes", text: "Please fix the zoom." } },
  { id: "01T", at: "2026-12-04T10:10:00Z", from: "lead:vL", to: "system", type: "propose-ticket", body: { id: "new-1", title: "Add a thing", text: "Do it." } },
];
const props = (o: object = {}) => ({ ticket: lead, tickets: [lead, worker, draft], messages, dismiss: async () => {}, answer: async () => {}, ...o });
const needs = () => [...document.querySelectorAll('section[aria-labelledby="conv-needs-h"] li')] as HTMLElement[];
const flush = () => m.act(async () => void (await new Promise((r) => setTimeout(r, 0))));

test("the pane is the agent, Needs you, Read the ticket, then the timeline", () => {
  const v = m.mount("conv", props());
  const aside = document.querySelector('aside[aria-label="Facts"]')!;
  const heads = [...aside.querySelectorAll("h3, a")].map((e) => e.textContent);
  const at = (s: string) => heads.findIndex((h) => h?.startsWith(s));
  assert.ok(at("Agents") === 0, JSON.stringify(heads));
  assert.ok(at("Agents") < at("Needs you") && at("Needs you") < at("Read the ticket") && at("Read the ticket") < at("Timeline"), JSON.stringify(heads));
  assert.ok(!aside.textContent!.includes("Do it."), "the ticket's text is not in the pane");
  assert.match(aside.querySelector("a[href*='?read']")!.getAttribute("href")!, /\/tickets\/lead-1\?read$/);
  v.unmount();
});

test("Needs you lists this conversation's open requests, one line each, in time order; nothing open, no section", () => {
  const v = m.mount("conv", props());
  assert.deepEqual(needs().map((l) => l.dataset.kind), ["question", "review", "ticket"]);
  assert.match(needs()[0].textContent!, /question.*Which way should the zoom go\?/);
  assert.match(needs()[1].textContent!, /proposed review.*Please fix the zoom\./);
  assert.match(needs()[2].textContent!, /proposed ticket.*Add a thing/);
  v.rerender(props({ messages: [messages[0], { id: "01A", from: "human", to: "room:ticket:lead-1", type: "answer", re: "01Q", body: { text: "Left" } }] }));
  assert.equal(needs().length, 0, "answered");
  assert.ok(!document.body.textContent!.includes("Needs you"));
  v.unmount();
});

test("clicking a line scrolls the thread to its message; a question gets its answer box focused, a proposal is lit briefly", async () => {
  const v = m.mount("conv", props());
  scrolled.length = 0;
  const click = (i: number) => m.act(() => void (needs()[i].querySelector("button")!.click()));
  await click(0);
  assert.equal(scrolled.at(-1), "01Q");
  assert.equal(document.activeElement, document.querySelector('li[data-msg="01Q"] textarea'));
  await click(1);
  const card = document.querySelector('li[data-msg="01R"]') as HTMLElement;
  assert.equal(scrolled.at(-1), "01R");
  assert.ok(card.classList.contains("glow"), "highlighted");
  await click(2);
  assert.equal(scrolled.at(-1), "01T");
  v.unmount();
});

test("Dismiss is on proposals only, and a dismissed proposal leaves Needs you and reads dismissed in the thread", async () => {
  const sent: string[][] = [];
  const v = m.mount("conv", props({ dismiss: async (t: string, id: string) => void sent.push([t, id]) }));
  const dismissers = needs().map((l) => [...l.querySelectorAll("button")].filter((b) => b.textContent === "Dismiss").length);
  assert.deepEqual(dismissers, [0, 1, 1]);
  await m.act(() => void ([...needs()[1].querySelectorAll("button")].find((b) => b.textContent === "Dismiss")!.click()));
  await flush();
  assert.deepEqual(sent, [["lead-1", "01R"]]);
  assert.deepEqual(needs().map((l) => l.dataset.kind), ["question", "ticket"]);
  const card = document.querySelector('li[data-msg="01R"]')!;
  assert.match(card.textContent!, /dismissed/);
  assert.ok(![...card.querySelectorAll("button")].some((b) => /Post|Edit|Copy/.test(b.textContent!)), "no buttons");
  await m.act(() => void ([...needs()[1].querySelectorAll("button")].find((b) => b.textContent === "Dismiss")!.click()));
  await flush();
  assert.match(document.querySelector('li[data-msg="01T"]')!.textContent!, /dismissed/);
  assert.ok(![...document.querySelectorAll('li[data-msg="01T"] button')].some((b) => b.textContent === "Queue"));
  v.unmount();
});

test("a refused Dismiss says why and keeps the line", async () => {
  const v = m.mount("conv", props({ dismiss: async () => Promise.reject(new Error("01R isn't an open proposal")) }));
  await m.act(() => void ([...needs()[1].querySelectorAll("button")].find((b) => b.textContent === "Dismiss")!.click()));
  await flush();
  assert.equal(needs().length, 3);
  assert.match(document.body.textContent!, /isn't an open proposal/);
  v.unmount();
});

test("Queue and Discard end a proposed ticket's line", () => {
  const v = m.mount("conv", props());
  assert.equal(needs().length, 3);
  v.rerender(props({ tickets: [lead, worker, { ...(draft as object), state: "queued" }] }));
  assert.deepEqual(needs().map((l) => l.dataset.kind), ["question", "review"], "queued");
  v.rerender(props({ tickets: [lead, worker] }));
  assert.deepEqual(needs().map((l) => l.dataset.kind), ["question", "review"], "discarded");
  v.unmount();
});

test("Read the ticket is the ticket's document, read-only, with the way back", () => {
  const started = { ticket: "w-1", title: "Fix the zoom", state: "in-flight", role: "worker" } as never;
  const v = m.mount("read", { ticket: started, read: { text: "## Goal\n\nMake the **zoom** right." } });
  const text = document.querySelector('[aria-label="The ticket\'s text"]')!;
  assert.match(text.innerHTML, /<h2[^>]*>Goal<\/h2>/);
  assert.match(text.innerHTML, /<strong>zoom<\/strong>/);
  assert.equal([...document.querySelectorAll("a")].find((a) => /back to the conversation/.test(a.textContent!))?.getAttribute("href")?.endsWith("/messages/w-1"), true);
  assert.ok(![...document.querySelectorAll("button")].some((b) => /Queue|Edit|Discard|Stop/.test(b.textContent!)));
  v.unmount();
  // A draft read this way is read-only too.
  const w = m.mount("read", { ticket: { ticket: "d", title: "A draft", state: "draft", text: "Text." } as never, read: {} });
  assert.ok(![...document.querySelectorAll("button")].some((b) => /Queue|Edit|Discard/.test(b.textContent!)));
  assert.match(document.body.textContent!, /Text\./);
  w.unmount();
});
