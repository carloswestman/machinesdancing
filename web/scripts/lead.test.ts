// The Lead tab's parts and the Tickets page's line in a DOM (jsdom).
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";

const dom = new JSDOM("<!doctype html><body><div id=root></div></body>", { pretendToBeVisual: true, url: "http://localhost/lead" });
for (const k of ["window", "document", "navigator", "HTMLElement", "HTMLTextAreaElement", "HTMLInputElement", "Node", "KeyboardEvent", "MutationObserver", "MouseEvent", "location", "history", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame"]) {
  Object.defineProperty(globalThis, k, { value: (dom.window as never as Record<string, unknown>)[k], configurable: true, writable: true });
}
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
const win = dom.window as unknown as Window & typeof globalThis;

type Mod = {
  act: (f: () => void | Promise<void>) => Promise<void> | void;
  mount: (which: "start" | "running" | "tickets" | "chat", props: unknown) => () => void;
};
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-lead-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/lead.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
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

(win.HTMLElement.prototype as { scrollIntoView: () => void }).scrollIntoView = () => {};

const choices = { roles: [{ role: "worker", repos: ["o/r"], delivers: "pull-request" }, { role: "lead", repos: ["o/r"], delivers: "messages" }] };
const agent = (o: object = {}) => ({ role: "lead", vm: "vmL", status: "active", turns: 2, tokens: 900, in_turn: false, budget: { turns: 60, tokens: 10_000_000 }, waiting_for_answer: null, ...o });
const lead = (o: object = {}) => ({ ticket: "lead-1203-2031", title: "Zoom", state: "in-flight", role: "lead", agents: [agent()], ...o }) as never;
const text = () => document.body.textContent ?? "";
const box = () => document.querySelector("textarea") as HTMLTextAreaElement;
const buttons = (label: string) => [...document.querySelectorAll("button")].filter((b) => b.textContent === label) as HTMLButtonElement[];
const type = async (t: string) => {
  await m.act(() => {
    const set = Object.getOwnPropertyDescriptor(win.HTMLTextAreaElement.prototype, "value")!.set!;
    set.call(box(), t);
    box().dispatchEvent(new win.Event("input", { bubbles: true }));
  });
};
const flush = () => m.act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const msg = (id: string, from: string, to: string, type: string, body: object) => ({ id, from, to, type, body });

test("with no lead: one box, and Start sends a queued ticket for the lead's role with a lead- id", async () => {
  const sent: Record<string, unknown>[] = [];
  const un = m.mount("start", { choices, start: async (b: Record<string, unknown>) => void sent.push(b) });
  assert.match(text(), /What do you want to work on\?/);
  assert.equal(buttons("Start")[0].disabled, true, "nothing written");
  await type("Let me zoom the graph\nand stop it jumping");
  await m.act(() => void buttons("Start")[0].click());
  await flush();
  assert.equal(sent.length, 1);
  assert.match(sent[0].id as string, /^lead-\d{4}-\d{4}$/);
  assert.equal(sent[0].role, "lead");
  assert.equal(sent[0].state, "queued");
  assert.equal(sent[0].title, "Let me zoom the graph");
  assert.equal(sent[0].text, "Let me zoom the graph\nand stop it jumping");
  un();
});

test("while it starts, the page says so", () => {
  const un = m.mount("start", { choices, start: async () => {}, starting: true });
  assert.match(text(), /Starting the lead…/);
  assert.equal(box(), null);
  un();
});

const running = (o: object = {}) => ({ lead: lead(), drafts: [], messages: [], ask: async () => {}, stop: async () => {}, ...o });

test("with a lead: the Conversation, its state line, and the note box that costs a turn", async () => {
  const un = m.mount("running", running({ messages: [msg("M1", "human", "lead:vmL", "note", { text: "hi" }), msg("M2", "lead:vmL", "human", "reply", { text: "hello" }), msg("M3", "lead:vmL", "human", "question", { text: "which?" })] }));
  assert.ok(document.querySelector('ol[aria-label="Conversation"]'));
  assert.match(text(), /hello/);
  assert.match(text(), /idle: waiting for a note · turns 2 of 60/);
  assert.match(text(), /A note costs a turn/);
  un();
});

test("a parked lead's status line says parked · in-flight", () => {
  const parked = lead({ agents: [{ role: "lead", vm: "vmL", turns: 2, tokens: 10, in_turn: false, budget: { turns: 60 }, status: "parked", parked_since: "2026-12-17T17:42:00Z", parked_reason: "in-flight" }] });
  const un = m.mount("running", running({ lead: parked }));
  assert.match(text(), /parked · in-flight · turns/);
  un();
});

test("the Lead tab says the slot it holds, and the hint only when tickets wait", async () => {
  let un = m.mount("running", running({ slots: { max: 2, used: 1 }, queue: [] }));
  assert.match(text(), /holds 1 of 2 slots/);
  assert.doesNotMatch(text(), /queued|Close the lead to free/);
  un();
  un = m.mount("running", running({ slots: { max: 2, used: 2 }, queue: ["a"] }));
  assert.match(text(), /holds 1 of 2 slots · 1 ticket queued · Close the lead to free its slot/);
  un();
  un = m.mount("running", running({ slots: { max: 2, used: 2 }, queue: ["a", "b"] }));
  assert.match(text(), /2 tickets queued/);
  un();
});

test("a note goes to the lead's VM, and Ctrl+Enter sends it", async () => {
  const sent: [string, string | undefined][] = [];
  const un = m.mount("running", running({ ask: async (t: string, to?: string) => void sent.push([t, to]) }));
  await type("one thing");
  await m.act(() => void box().dispatchEvent(new win.KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, bubbles: true, cancelable: true })));
  await flush();
  assert.deepEqual(sent, [["one thing", undefined]], "one agent: the page's ask names it");
  un();
});

test("the tickets it proposed are listed, each linking its reading view; a count when many", () => {
  const d = (n: number) => ({ ticket: `d${n}`, title: `Draft ${n}`, state: "draft", origin: "lead:vmL" });
  let un = m.mount("running", running({ drafts: [d(1), d(2)] }));
  const links = [...document.querySelectorAll("a")].map((a) => [a.textContent, a.getAttribute("href")]);
  assert.deepEqual(links, [["Draft 1", "/tickets/d1"], ["Draft 2", "/tickets/d2"]]);
  assert.match(text(), /Tickets it proposed/);
  assert.equal([...document.querySelectorAll(".chip")].filter((c) => c.textContent === "draft").length, 2, "each row has its state");
  assert.ok(!/\(2\)/.test(text()));
  un();
  un = m.mount("running", running({ drafts: [d(1), d(2), d(3), d(4), d(5)] }));
  assert.match(text(), /\(5\)/);
  un();
});

test("Close asks first, saying the conversation stays, and only then stops the lead", async () => {
  const stopped: number[] = [];
  const un = m.mount("running", running({ stop: async () => void stopped.push(1) }));
  await m.act(() => void buttons("Close the lead")[0].click());
  assert.deepEqual(stopped, [], "asking is not stopping");
  assert.match(text(), /conversation stays in the record/);
  await m.act(() => void buttons("Keep it open")[0].click());
  assert.deepEqual(stopped, []);
  await m.act(() => void buttons("Close the lead")[0].click());
  await m.act(() => void buttons("Close it")[0].click());
  await flush();
  assert.deepEqual(stopped, [1]);
  un();
});

test("the Tickets page leaves the running lead out of the open list and says so in one line", () => {
  const state = { loading: false, data: { tickets: [lead(), { ticket: "w1", title: "Work", state: "in-flight", role: "worker", agents: [] }], choices } } as never;
  const un = m.mount("tickets", { state });
  const links = [...document.querySelectorAll("a")].map((a) => [a.textContent, a.getAttribute("href")]);
  assert.ok(links.some(([t, h]) => t === "Lead running · open" && h === "/lead"));
  assert.ok(links.some(([t]) => t === "w1"));
  assert.ok(!links.some(([t]) => t === "lead-1203-2031"), "the lead isn't a card");
  un();
  const none = m.mount("tickets", { state: { loading: false, data: { tickets: [{ ticket: "w1", state: "in-flight", role: "worker", agents: [] }], choices } } });
  assert.ok(![...document.querySelectorAll("a")].some((a) => a.textContent === "Lead running · open"));
  none();
});

test("in the Conversation, system stays, with a title that says who it is", () => {
  const un = m.mount("chat", { messages: [msg("M1", "system", "lead:vmL", "task", { text: "go" })] });
  const sys = [...document.querySelectorAll("span")].find((s) => s.textContent?.startsWith("system"))!;
  assert.equal(sys.getAttribute("title"), "system: regisseur, the control plane");
  assert.match(sys.textContent ?? "", /^system/);
  un();
});

test("the note box stays mounted while the lead has no VM yet, disabled", () => {
  const un = m.mount("running", running({ lead: lead({ state: "queued", agents: [] }) }));
  assert.ok(box());
  assert.equal(box().disabled, true);
  assert.match(text(), /Write to the lead/);
  un();
});
