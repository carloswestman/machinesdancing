// The Ticket section of the facts pane: the ticket's text as Markdown, folded and unfolded, absent without text (jsdom).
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
  mount: (text?: string) => () => void;
};
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-ticket-text-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/ticket-text.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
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


// jsdom lays nothing out: say what overflows.
const fit = (over: boolean) => {
  Object.defineProperty(win.HTMLElement.prototype, "scrollHeight", { configurable: true, get: () => (over ? 200 : 50) });
  Object.defineProperty(win.HTMLElement.prototype, "clientHeight", { configurable: true, get: () => 100 });
};
const toggle = () => document.querySelector("button[aria-expanded]") as HTMLButtonElement;

test("the section shows the text as Markdown, folded, and unfolds", async () => {
  fit(true);
  const un = m.mount("Do **this**.\n\n- one\n- two\n");
  assert.equal(document.querySelector("h3")!.textContent, "Ticket");
  assert.equal(document.querySelector("strong")!.textContent, "this");
  assert.equal(document.querySelectorAll("li").length, 2);
  assert.ok(document.querySelector(".line-clamp-6"), "folded");
  assert.equal(toggle().getAttribute("aria-expanded"), "false");
  await m.act(async () => void toggle().click());
  assert.equal(document.querySelector(".line-clamp-6"), null, "unfolded");
  assert.equal(toggle().getAttribute("aria-expanded"), "true");
  un();
});

test("a text that fits has no control", () => {
  fit(false);
  const un = m.mount("One line.");
  assert.equal(document.querySelector("h3")!.textContent, "Ticket");
  assert.equal(document.querySelector("button"), null);
  un();
});

test("the section is a panel, its text small", () => {
  fit(true);
  const un = m.mount("## Why\n\nBecause.");
  assert.ok(document.querySelector("section.panel"));
  assert.ok(document.querySelector(".prose-sm"));
  un();
});

test("no section without text", () => {
  for (const t of [undefined, "", "  \n"]) {
    const un = m.mount(t);
    assert.equal(document.querySelector("h3"), null);
    un();
  }
});
