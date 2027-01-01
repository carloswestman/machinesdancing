// The console's New conversation, the lead's drafts and the Tickets page in a DOM (jsdom).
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
  mount: (which: "start" | "new" | "drafts" | "tickets" | "chat", props: unknown) => () => void;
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
  assert.ok(document.querySelector("form[data-composer]"), "the shared composer");
  assert.equal(box().placeholder, "What do you want to work on?");
  assert.equal(box().rows, 1);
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

test("Enter starts the lead; Shift+Enter does not", async () => {
  const sent: unknown[] = [];
  const un = m.mount("start", { choices, start: async (b: unknown) => void sent.push(b) });
  await type("a plan");
  const key = (init: object) => box().dispatchEvent(new win.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }));
  await m.act(() => void key({ shiftKey: true }));
  await flush();
  assert.equal(sent.length, 0);
  await m.act(() => void key({}));
  await flush();
  assert.equal(sent.length, 1);
  un();
});

test("while it starts, the page says so", () => {
  const un = m.mount("start", { choices, start: async () => {}, starting: true });
  assert.match(text(), /Starting the lead…/);
  assert.equal(box(), null);
  un();
});

test("the tickets it proposed are listed, each linking its reading view; a count when many", () => {
  const d = (n: number) => ({ ticket: `d${n}`, title: `Draft ${n}`, state: "draft", origin: "lead:vmL" });
  let un = m.mount("drafts", { drafts: [d(1), d(2)] });
  const links = [...document.querySelectorAll("a")].map((a) => [a.textContent, a.getAttribute("href")]);
  assert.deepEqual(links, [["Draft 1", "/tickets/d1"], ["Draft 2", "/tickets/d2"]]);
  assert.match(text(), /Tickets it proposed/);
  assert.equal([...document.querySelectorAll(".chip")].filter((c) => c.textContent === "draft").length, 2, "each row has its state");
  assert.ok(!/\(2\)/.test(text()));
  un();
  un = m.mount("drafts", { drafts: [d(1), d(2), d(3), d(4), d(5)] });
  assert.match(text(), /\(5\)/);
  un();
});

test("New conversation writes a queued lead ticket and then says which conversation to open", async () => {
  const written: Record<string, unknown>[] = [];
  const started: string[] = [];
  const un = m.mount("new", { choices, started: (id: string) => void started.push(id), cancel: () => {}, writeTicket: async (b: Record<string, unknown>) => void written.push(b) });
  await type("Plan the zoom work");
  await m.act(() => void buttons("Start")[0].click());
  await flush();
  assert.equal(written.length, 1);
  assert.equal(written[0].role, "lead");
  assert.equal(written[0].state, "queued");
  assert.equal(written[0].text, "Plan the zoom work");
  assert.deepEqual(started, [written[0].id]);
  un();
});

test("with two roles that deliver messages, New conversation asks which", async () => {
  const two = { roles: [...choices.roles, { role: "planner", repos: ["o/r"], delivers: "messages" }] };
  const written: Record<string, unknown>[] = [];
  const un = m.mount("new", { choices: two, started: () => {}, cancel: () => {}, writeTicket: async (b: Record<string, unknown>) => void written.push(b) });
  const pick = document.querySelector("select") as HTMLSelectElement;
  assert.deepEqual([...pick.options].map((o) => o.value), ["lead", "planner"]);
  await m.act(() => {
    pick.value = "planner";
    pick.dispatchEvent(new win.Event("change", { bubbles: true }));
  });
  await type("Plan");
  await m.act(() => void buttons("Start")[0].click());
  await flush();
  assert.equal(written[0].role, "planner");
  un();
});

test("the board doesn't list a running lead: a count links to Messages", () => {
  const state = { loading: false, data: { tickets: [lead(), { ticket: "w1", title: "Work", state: "in-flight", role: "worker", agents: [] }], choices } } as never;
  const un = m.mount("tickets", { state });
  const links = [...document.querySelectorAll("a")].map((a) => [a.textContent, a.getAttribute("href")]);
  assert.ok(links.some(([, h]) => h === "/messages/w1"), "the work ticket opens its conversation");
  assert.ok(!links.some(([t]) => t === "lead-1203-2031"), "the lead isn't a line");
  assert.ok(links.some(([t, h]) => t === "1 lead running" && h === "/messages"));
  un();
});

test("in the Conversation, system stays, with a title that says who it is", () => {
  const un = m.mount("chat", { messages: [msg("M1", "system", "lead:vmL", "task", { text: "go" })] });
  const sys = [...document.querySelectorAll("span")].find((s) => s.textContent?.startsWith("system"))!;
  assert.equal(sys.getAttribute("title"), "system: regisseur, the control plane");
  assert.match(sys.textContent ?? "", /^system/);
  un();
});

const proposal = () => msg("P1", "worker:vmW", "system", "propose-ticket", { id: "next-one", title: "Next one", text: "Do it." });
const proposedReply = () => msg("P2", "system", "worker:vmW", "proposed", { ticket: "next-one", outcome: "draft" });
const btn = (l: string) => buttons(l)[0];

test("a propose-ticket message of a draft has Queue, Edit and Discard; Queue makes the draft card's write", async () => {
  const calls: string[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (p: string) => {
    calls.push(String(p));
    return new Response(JSON.stringify(String(p).endsWith("/session") ? { token: "T" } : { ticket: "next-one", state: "queued" }), { status: 200, headers: { "Content-Type": "application/json" } });
  }) as never;
  const un = m.mount("chat", { messages: [proposal(), proposedReply()], proposals: { tickets: [{ ticket: "next-one", title: "Next one", state: "draft" }] } });
  for (const w of ["Queue", "Edit", "Discard"]) assert.equal(buttons(w).length, 1, w);
  await m.act(async () => void btn("Queue").click());
  await flush();
  assert.ok(calls.some((c) => c.endsWith("/tickets/next-one/queue")), calls.join());
  globalThis.fetch = real;
  un();
});

test("a propose-ticket message of a queued or discarded ticket has no buttons and says its state", () => {
  const un = m.mount("chat", { messages: [proposal(), proposedReply()], proposals: { tickets: [{ ticket: "next-one", title: "Next one", state: "queued" }] } });
  for (const w of ["Queue", "Edit", "Discard"]) assert.equal(buttons(w).length, 0, w);
  assert.ok([...document.querySelectorAll(".chip")].some((c) => c.textContent === "queued"));
  assert.ok([...document.querySelectorAll("a")].some((a) => a.textContent === "Next one"));
  un();
  const un2 = m.mount("chat", { messages: [proposal(), proposedReply()], proposals: { tickets: [] } });
  for (const w of ["Queue", "Edit", "Discard"]) assert.equal(buttons(w).length, 0, w);
  assert.ok([...document.querySelectorAll(".chip")].some((c) => c.textContent === "discarded"));
  un2();
});

test("a proposal shows its title in every state, and its proposed reply isn't repeated beside it", () => {
  const un = m.mount("chat", { messages: [proposal(), proposedReply()], proposals: { tickets: [{ ticket: "next-one", title: "Next one", state: "draft" }] } });
  assert.ok([...document.querySelectorAll("p")].some((p) => p.textContent === "Next one"));
  assert.equal([...document.querySelectorAll("article")].length, 1);
  un();
});
