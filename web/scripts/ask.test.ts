// The Ask box in a DOM (jsdom): its states, and a reply's link to its note.
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";

const dom = new JSDOM("<!doctype html><body><div id=root></div></body>", { pretendToBeVisual: true });
for (const k of ["window", "document", "navigator", "HTMLElement", "HTMLTextAreaElement", "Node", "MutationObserver", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame"]) {
  Object.defineProperty(globalThis, k, { value: (dom.window as never as Record<string, unknown>)[k], configurable: true, writable: true });
}
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
const win = dom.window as unknown as Window & typeof globalThis;

type Mod = {
  act: (f: () => void | Promise<void>) => Promise<void> | void;
  mount: (which: "ask" | "chat", props: unknown) => () => void;
  ApiError: new (message: string, tool?: string, available?: boolean) => Error;
};
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-ask-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/ask.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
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
const ticket = (o: object = {}) => ({ ticket: "t1", state: "in-flight", agents: [agent("vmA")], ...o }) as never;
const box = () => document.querySelector("textarea") as HTMLTextAreaElement;
const button = () => document.querySelector("button[type=submit]") as HTMLButtonElement;
const type = async (text: string) => {
  await m.act(() => {
    const set = Object.getOwnPropertyDescriptor(win.HTMLTextAreaElement.prototype, "value")!.set!;
    set.call(box(), text);
    box().dispatchEvent(new win.Event("input", { bubbles: true }));
  });
};
const flush = () => m.act(async () => void (await new Promise((r) => setTimeout(r, 0))));

const key = (init: object) => box().dispatchEvent(new win.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }));

test("the box is there for a ticket with an agent: the shared composer, one line, no label or help text", () => {
  const un = m.mount("ask", { ticket: ticket(), ask: async () => {} });
  assert.ok(box());
  assert.ok(document.querySelector("form[data-composer]"), "the shared composer");
  assert.equal(box().rows, 1);
  assert.equal(box().placeholder, "Message the lead…");
  assert.equal(document.querySelector("label")!.className, "sr-only");
  assert.ok(!/A note costs/.test(document.body.textContent ?? ""), "no help line");
  assert.equal(button().textContent, "Send");
  assert.equal(button().disabled, true, "nothing to send");
  assert.ok(box().parentElement!.contains(button()), "the button is on the box's line");
  un();
});

test("a room's box says so", () => {
  const un = m.mount("ask", { ticket: ticket(), ask: async () => {}, room: true });
  assert.equal(box().placeholder, "Message the room…");
  un();
});

test("Enter sends; Shift+Enter does not", async () => {
  const sent: string[] = [];
  const un = m.mount("ask", { ticket: ticket(), ask: async (t: string) => void sent.push(t) });
  await type("hi");
  await m.act(() => void key({ shiftKey: true }));
  await flush();
  assert.deepEqual(sent, [], "Shift+Enter is a new line");
  await m.act(() => void key({}));
  await flush();
  assert.deepEqual(sent, ["hi"]);
  un();
});

test("an answer box is the shared composer too, and Enter sends its answer", async () => {
  const answered: string[] = [];
  const q = { id: "Q1", from: "worker:vmA", to: "human", type: "question", body: { text: "which?" } };
  const un = m.mount("chat", { messages: [q], answer: async (_m: unknown, t: string) => void answered.push(t) });
  assert.ok(document.querySelector("form[data-composer]"));
  assert.equal(box().placeholder, "Answer the worker…");
  assert.equal(button().textContent, "Answer");
  assert.equal(button().disabled, true);
  await type("the first");
  await m.act(() => void key({}));
  await flush();
  assert.deepEqual(answered, ["the first"]);
  un();
});

test("it is not there for a finished ticket, one with no agent, or a page that can't ask", () => {
  for (const props of [{ ticket: ticket({ state: "done" }) }, { ticket: ticket({ state: "cancelled" }) }, { ticket: ticket({ agents: [] }) }, { ticket: undefined }, { ticket: ticket(), ask: undefined }]) {
    const un = m.mount("ask", { ask: async () => {}, ...props });
    assert.equal(box(), null, JSON.stringify(props));
    un();
  }
});

test("sending disables it; sent, it clears and keeps focus", async () => {
  let done!: () => void;
  const sent: [string, string | undefined][] = [];
  const un = m.mount("ask", { ticket: ticket(), ask: (t: string, to?: string) => new Promise<void>((r) => ((done = r), sent.push([t, to]))) });
  box().focus();
  await type("How is it going?");
  await m.act(() => void button().click());
  assert.deepEqual(sent, [["How is it going?", undefined]]);
  assert.equal(box().disabled, true);
  assert.equal(button().textContent, "Sending…");
  await m.act(async () => done());
  assert.equal(box().disabled, false);
  assert.equal(box().value, "");
  assert.equal(document.activeElement, box());
  un();
});

test("Ctrl+Enter and Cmd+Enter send", async () => {
  for (const mod of ["ctrlKey", "metaKey"]) {
    const sent: string[] = [];
    const un = m.mount("ask", { ticket: ticket(), ask: async (t: string) => void sent.push(t) });
    await type("hi");
    await m.act(() => void box().dispatchEvent(new win.KeyboardEvent("keydown", { key: "Enter", [mod]: true, bubbles: true, cancelable: true })));
    await flush();
    assert.deepEqual(sent, ["hi"], mod);
    un();
  }
});

test("a refusal shows its reason and its tool, and the text stays", async () => {
  const un = m.mount("ask", { ticket: ticket(), ask: async () => Promise.reject(new m.ApiError("a note costs a turn, and this ticket's budget of 5 turns is spent", "mime", true)) });
  await type("one more");
  await m.act(() => void button().click());
  await flush();
  assert.match(document.body.textContent ?? "", /mime: a note costs a turn, and this ticket's budget of 5 turns is spent/);
  assert.equal(box().value, "one more");
  assert.equal(box().disabled, false);
  un();
});

test("with several agents the note names one", async () => {
  const sent: [string, string | undefined][] = [];
  const un = m.mount("ask", { ticket: ticket({ agents: [agent("vmA"), agent("vmB")] }), ask: async (t: string, to?: string) => void sent.push([t, to]) });
  const sel = document.querySelector("select") as HTMLSelectElement;
  await m.act(() => {
    sel.value = "worker:vmB";
    sel.dispatchEvent(new win.Event("change", { bubbles: true }));
  });
  await type("you");
  await m.act(() => void button().click());
  await flush();
  assert.deepEqual(sent, [["you", "worker:vmB"]]);
  un();
});

const msg = (id: string, from: string, to: string, type: string, body: object) => ({ id, from, to, type, body });

test("a note is the human's bubble, a reply the agent's, and the reply links to its note", async () => {
  const NOTE = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
  const scrolled: string[] = [];
  (win.HTMLElement.prototype as { scrollIntoView: () => void }).scrollIntoView = function (this: HTMLElement) {
    scrolled.push(this.dataset.msg ?? "end");
  };
  const un = m.mount("chat", {
    messages: [msg(NOTE, "human", "worker:vmA", "note", { text: "status?" }), msg("R1", "worker:vmA", "human", "reply", { text: "fine", note: NOTE }), msg("R2", "worker:vmA", "human", "reply", { text: "again", note: "01ARZ3NDEKTSV4RRFFQ69G5FAW" })],
  });
  const chips = [...document.querySelectorAll(".chip")].map((c) => c.textContent);
  assert.deepEqual(chips, ["your note", "reply", "reply"]);
  const links = [...document.querySelectorAll("a")].filter((a) => a.textContent === "↩ to your note");
  assert.equal(links.length, 1, "only a reply whose note is in the list links");
  scrolled.length = 0;
  await m.act(() => void links[0].click());
  assert.deepEqual(scrolled, [NOTE]);
  assert.ok(!document.querySelector(".text-human"), "no question amber");
  un();
});
