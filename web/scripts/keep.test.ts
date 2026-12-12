// Text typed and not sent stays when its box is unmounted (a tab switch) and comes back, in its own box only (jsdom).
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";

const dom = new JSDOM("<!doctype html><body><div id=root></div></body>", { pretendToBeVisual: true });
for (const k of ["window", "document", "navigator", "HTMLElement", "HTMLTextAreaElement", "HTMLInputElement", "KeyboardEvent", "MouseEvent", "location", "history", "Node", "MutationObserver", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame"]) {
  Object.defineProperty(globalThis, k, { value: (dom.window as never as Record<string, unknown>)[k], configurable: true, writable: true });
}
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
const win = dom.window as unknown as Window & typeof globalThis;
(win.HTMLElement.prototype as { scrollIntoView: () => void }).scrollIntoView = () => {};

type Mod = {
  act: (f: () => void | Promise<void>) => Promise<void> | void;
  mount: (which: "ask" | "chat" | "lead" | "form" | "feed", props: unknown) => () => void;
  keptFields: (ticket?: string) => unknown;
};
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-keep-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/keep.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
    ssr: { noExternal: true },
  });
  // React's scheduler keeps a MessageChannel open, and so the process: close them after the tests.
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


const agent = (vm: string) => ({ role: "worker", vm, status: "active", turns: 1, tokens: 1, in_turn: false, waiting_for_answer: null });
const ticket = (id: string) => ({ ticket: id, state: "in-flight", agents: [agent("vmA")] }) as never;
const areas = () => [...document.querySelectorAll("textarea")] as HTMLTextAreaElement[];
const put = async (el: HTMLTextAreaElement | HTMLInputElement, text: string) => {
  const proto = el instanceof win.HTMLTextAreaElement ? win.HTMLTextAreaElement.prototype : win.HTMLInputElement.prototype;
  await m.act(() => {
    Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, text);
    el.dispatchEvent(new win.Event("input", { bubbles: true }));
  });
};
const submit = () => m.act(async () => void (document.querySelector("button[type=submit]") as HTMLButtonElement).click());
const flush = () => m.act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const question = (id: string) => ({ id, from: "worker:vmA", to: "human", type: "question", body: { text: "which?" } });

test("a note keeps its text over a tab switch, for its ticket only, and is empty after Send", async () => {
  const sent: string[] = [];
  const ask = async (t: string) => void sent.push(t);
  let un = m.mount("ask", { ticket: ticket("t1"), ask });
  await put(areas()[0], "half a note");
  un();
  un = m.mount("ask", { ticket: ticket("t2"), ask });
  assert.equal(areas()[0].value, "", "another ticket's box is empty");
  un();
  un = m.mount("ask", { ticket: ticket("t1"), ask });
  assert.equal(areas()[0].value, "half a note");
  await submit();
  await flush();
  assert.deepEqual(sent, ["half a note"]);
  assert.equal(areas()[0].value, "");
  un();
  un = m.mount("ask", { ticket: ticket("t1"), ask });
  assert.equal(areas()[0].value, "", "stays empty");
  un();
});

test("a failed send keeps the text", async () => {
  let un = m.mount("ask", { ticket: ticket("t3"), ask: async () => Promise.reject(new Error("no")) });
  await put(areas()[0], "keep me");
  await submit();
  await flush();
  un();
  un = m.mount("ask", { ticket: ticket("t3"), ask: async () => {} });
  assert.equal(areas()[0].value, "keep me");
  un();
});

test("an answer keeps its text per question, and is empty after Send", async () => {
  const answered: string[] = [];
  const props = { messages: [question("Q1"), question("Q2")], answer: async (_m: unknown, t: string) => void answered.push(t) };
  let un = m.mount("chat", props);
  assert.equal(areas().length, 2);
  await put(areas()[1], "for Q2");
  un();
  un = m.mount("chat", props);
  assert.deepEqual(areas().map((a) => a.value), ["", "for Q2"]);
  await m.act(async () => void (areas()[1].closest("form")!.querySelector("button[type=submit]") as HTMLButtonElement).click());
  await flush();
  assert.deepEqual(answered, ["for Q2"]);
  assert.deepEqual(areas().map((a) => a.value), ["", ""]);
  un();
  un = m.mount("chat", props);
  assert.deepEqual(areas().map((a) => a.value), ["", ""]);
  un();
});

test("the Lead's message box keeps its text, apart from the ticket page's note box", async () => {
  const lead = ticket("lead1");
  const props = { lead, drafts: [], messages: [], ask: async () => {}, stop: async () => {} };
  let un = m.mount("lead", props);
  await put(areas()[0], "to the lead");
  un();
  un = m.mount("lead", props);
  assert.equal(areas()[0].value, "to the lead");
  un();
  un = m.mount("ask", { ticket: lead, ask: async () => {} });
  assert.equal(areas()[0].value, "", "the ticket page's box is its own");
  un();
});

test("the new-ticket form keeps its fields over a tab switch, and is empty after it is sent", async () => {
  const sent: unknown[] = [];
  const props = { done() {}, cancel() {}, send: async (b: unknown) => void sent.push(b) };
  let un = m.mount("form", props);
  await put(document.querySelector("#nt-title") as HTMLInputElement, "My ticket");
  await put(areas()[0], "the plan");
  un();
  un = m.mount("form", props);
  assert.equal((document.querySelector("#nt-title") as HTMLInputElement).value, "My ticket");
  assert.equal((document.querySelector("#nt-id") as HTMLInputElement).value, "my-ticket");
  assert.equal(areas()[0].value, "the plan");
  await m.act(async () => void (document.querySelector("form") as HTMLFormElement).dispatchEvent(new win.Event("submit", { bubbles: true, cancelable: true })));
  const yes = [...document.querySelectorAll("button")].find((b) => /^(Queue|Yes|Confirm)/.test(b.textContent ?? "") && b.getAttribute("type") !== "submit");
  if (yes) {
    await m.act(async () => void (yes as HTMLButtonElement).click());
    await flush();
  }
  un();
  un = m.mount("form", props);
  assert.equal(sent.length, 1, "it was sent");
  assert.equal((document.querySelector("#nt-title") as HTMLInputElement).value, "", "sent: empty");
  un();
});

test("a form emptied again is not kept", async () => {
  const props = { done() {}, cancel() {} };
  const un = m.mount("form", props);
  const title = document.querySelector("#nt-title") as HTMLInputElement;
  await put(title, "x");
  assert.ok(m.keptFields(), "kept while it differs");
  await put(title, "");
  assert.equal(m.keptFields(), undefined, "forgotten when back to empty");
  un();
});

test("clicking an Activity row moves the time bar to that moment", async () => {
  const seeks: number[] = [];
  const items = [
    { key: "a", source: "mime", kind: "plain", text: "human → lead: try again", at: "2026-11-29T10:00:05Z" },
    { key: "b", source: "regisseur", kind: "plain", text: "no time here" },
  ];
  const un = m.mount("feed", { items, onPick: (at: number) => seeks.push(at) });
  const rows = [...document.querySelectorAll("li button")] as HTMLButtonElement[];
  assert.equal(rows.length, 1, "only a row with a time is a button");
  await m.act(() => void rows[0].click());
  assert.deepEqual(seeks, [Date.parse("2026-11-29T10:00:05Z")]);
  un();
});
