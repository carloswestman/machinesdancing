// The Follow control in the members line: follows and unfollows through the write functions; one lead, several, none (jsdom).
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
  mount: (props: unknown) => () => void;
};
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-follow-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/follow.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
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


const choices = { roles: [{ role: "lead", repos: ["o/r"], delivers: "messages" }] };
const lead = (id: string, title: string) => ({ ticket: id, title, state: "in-flight", role: "lead", agents: [{ role: "lead", vm: "v", status: "active", turns: 1, tokens: 1, in_turn: false }] });
const work = (o = {}) => ({ ticket: "w-1", title: "Fix it", state: "in-flight", role: "worker", agents: [], ...o });
const buttons = () => [...document.querySelectorAll("button")] as HTMLButtonElement[];
const click = (el: Element) => m.act(async () => void (el as HTMLElement).click());
const flush = () => m.act(async () => void (await new Promise((r) => setTimeout(r, 0))));

test("hidden with no running lead and no follower", () => {
  const un = m.mount({ ticket: work(), tickets: [work()], choices });
  assert.equal(document.body.textContent, "");
  un();
});

test("one running lead: the button names it and follows at once", async () => {
  const calls: string[][] = [];
  const un = m.mount({ ticket: work(), tickets: [work(), lead("lead-1", "Planning")], choices, follow: async (t: string, l: string) => void calls.push([t, l]) });
  assert.deepEqual(buttons().map((b) => b.textContent), ["+ Planning"]);
  await click(buttons()[0]);
  await flush();
  assert.deepEqual(calls, [["w-1", "lead-1"]]);
  un();
});

test("several running leads: + lead opens a menu, and choosing one follows", async () => {
  const calls: string[][] = [];
  const un = m.mount({ ticket: work(), tickets: [work(), lead("lead-1", "Planning"), lead("lead-2", "A very long title for review work")], choices, follow: async (t: string, l: string) => void calls.push([t, l]) });
  assert.deepEqual(buttons().map((b) => b.textContent), ["+ lead"]);
  await click(buttons()[0]);
  assert.deepEqual(buttons().slice(1).map((b) => b.textContent), ["Planning", "A very long t…"]);
  await click(buttons()[2]);
  await flush();
  assert.deepEqual(calls, [["w-1", "lead-2"]]);
  assert.equal(document.querySelector("[role=menu]"), null, "the menu closes");
  un();
});

test("a follower shows with a × that stops it; the leads left to attach stay offered", async () => {
  const calls: string[][] = [];
  const t = work({ followers: ["lead-1"] });
  const un = m.mount({ ticket: t, tickets: [t, lead("lead-1", "Planning"), lead("lead-2", "Review")], choices, unfollow: async (a: string, l: string) => void calls.push([a, l]) });
  assert.match(document.body.textContent ?? "", /Planning/);
  assert.deepEqual(buttons().map((b) => b.textContent), ["×", "+ Review"]);
  await click(buttons()[0]);
  await flush();
  assert.deepEqual(calls, [["w-1", "lead-1"]]);
  un();
});
