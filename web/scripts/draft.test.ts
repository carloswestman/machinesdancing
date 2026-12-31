// A draft read as a document, the one editor with Write and Preview, and the draft card (jsdom).
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";

const dom = new JSDOM("<!doctype html><body><div id=root></div></body>", { pretendToBeVisual: true });
for (const k of ["window", "document", "navigator", "HTMLElement", "HTMLTextAreaElement", "HTMLInputElement", "Node", "KeyboardEvent", "MutationObserver", "MouseEvent", "location", "history", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame"]) {
  Object.defineProperty(globalThis, k, { value: (dom.window as never as Record<string, unknown>)[k], configurable: true, writable: true });
}
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
const win = dom.window as unknown as Window & typeof globalThis;

type Mod = {
  act: (f: () => void | Promise<void>) => Promise<void> | void;
  mount: (which: "view" | "form" | "card", props: unknown) => () => void;
};
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-draft-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/draft.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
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


const draft = (o: object = {}) => ({ ticket: "d1", title: "A draft", state: "draft", text: "# Plan\n\nFirst *line*.\n\nSecond.\n\nThird.\n", ...o }) as never;
const area = () => document.querySelector("textarea") as HTMLTextAreaElement;
const click = (el: Element | null | undefined) => m.act(() => void (el as HTMLElement).dispatchEvent(new win.MouseEvent("mousedown", { bubbles: true, button: 0, cancelable: true })));
const tabBtn = (name: string) => [...document.querySelectorAll("[role=tab]")].find((b) => b.textContent === name);
const type = async (text: string) => {
  await m.act(() => {
    Object.getOwnPropertyDescriptor(win.HTMLTextAreaElement.prototype, "value")!.set!.call(area(), text);
    area().dispatchEvent(new win.Event("input", { bubbles: true }));
  });
};

test("a draft's view shows the rendered text and no textarea until Edit", async () => {
  const un = m.mount("view", { ticket: draft() });
  assert.equal(area(), null);
  assert.ok(!document.body.textContent!.includes("# Plan"), "the heading marker is rendered away");
  assert.match(document.body.textContent!, /Plan/);
  assert.ok(document.querySelector("em"), "inline Markdown rendered");
  const edit = [...document.querySelectorAll("button")].find((b) => b.textContent === "Edit")!;
  assert.ok([...document.querySelectorAll("button")].some((b) => b.textContent === "Queue"));
  await m.act(() => void edit.click());
  assert.ok(area());
  assert.match(area().value, /^# Plan/);
  un();
});

test("Write and Preview keep the same text", async () => {
  const un = m.mount("form", { draft: draft(), done() {}, cancel() {} });
  await type("Changed *text*");
  await click(tabBtn("Preview"));
  assert.equal(area(), null);
  assert.equal(document.querySelector("[role=tabpanel] em")?.textContent, "text");
  await click(tabBtn("Write"));
  assert.equal(area().value, "Changed *text*");
  un();
});

test("Ctrl+Enter and Cmd+Enter save as a draft", async () => {
  for (const mod of ["ctrlKey", "metaKey"]) {
    const sent: { state: string; text: string }[] = [];
    let done = 0;
    const un = m.mount("form", { draft: draft(), done: () => done++, cancel() {}, send: async (b: never) => void sent.push(b) });
    await type("new text");
    await m.act(() => void area().dispatchEvent(new win.KeyboardEvent("keydown", { key: "Enter", [mod]: true, bubbles: true, cancelable: true })));
    await m.act(async () => void (await new Promise((r) => setTimeout(r, 0))));
    assert.deepEqual(sent.map((s) => [s.state, s.text]), [["draft", "new text"]], mod);
    assert.equal(done, 1);
    un();
  }
});

test("a draft card shows two lines of text and links to the view", () => {
  const un = m.mount("card", { t: draft({ text: "one\n\ntwo\nthree\nfour" }), edit() {} });
  assert.equal(document.querySelector("p.text-muted.line-clamp-2")?.textContent, "one\ntwo");
  assert.equal(document.querySelector("a")?.getAttribute("href"), "/tickets/d1");
  assert.ok(!document.querySelector("textarea"));
  un();
});

test("a wrapped numbered list is one ol with its numbers; a wrapped paragraph flows; the card shows inline Markdown", () => {
  const text = "Some wrapped\ntext here.\n\n1. first\n   wraps\n   - nested\n2. second\n3. third\n";
  const un = m.mount("view", { ticket: draft({ text }) });
  assert.equal(document.querySelectorAll("ol").length, 1);
  assert.equal(document.querySelectorAll("ol > li").length, 3);
  assert.equal(document.querySelectorAll("ol ul li").length, 1);
  assert.ok(!document.querySelector("p.whitespace-pre-line"), "single newlines are spaces");
  un();
  const un2 = m.mount("card", { t: draft({ text: "use `lead` **now**" }), edit() {} });
  assert.equal(document.querySelector("p.line-clamp-2 code")?.textContent, "lead");
  assert.equal(document.querySelector("p.line-clamp-2 strong")?.textContent, "now");
  un2();
});

test("a ticket page is one document: title, facts, actions, text; no timeline, agents or message box", () => {
  const t = draft({ repo: "o/r", role: "worker", origin: "lead:vmL", origin_ticket: "lead-1" });
  const un = m.mount("view", { ticket: t });
  const body = document.body.textContent!;
  assert.equal(document.querySelector("h2")?.textContent, "A draft");
  assert.match(body, /← Tickets/);
  assert.equal([...document.querySelectorAll("a")].find((a) => a.textContent === "← Tickets")?.getAttribute("href"), "/tickets");
  assert.match(body, /repo o\/r/);
  assert.match(body, /proposed by lead:vmL, on lead-1/);
  assert.equal([...document.querySelectorAll("a")].find((a) => a.textContent === "lead-1")?.getAttribute("href"), "/messages/lead-1");
  for (const w of ["Queue", "Edit", "Discard"]) assert.ok([...document.querySelectorAll("button")].some((b) => b.textContent === w), w);
  assert.ok(!/Timeline|Agents|No messages/.test(body));
  assert.ok(!document.querySelector("textarea"));
  assert.ok(!document.querySelector(".text-muted .prose"), "the text is not muted");
  un();
});

test("a queued ticket's page says its place and offers Stop, not Queue, Edit or Discard", () => {
  const t = { ticket: "q2", title: "Second", state: "queued", role: "worker", text: undefined, work: "https://github.com/o/work" } as never;
  const un = m.mount("view", { ticket: t, list: { tickets: [t], queue: ["q1", "q2"] } });
  const body = document.body.textContent!;
  assert.match(body, /2nd in the queue/);
  const buttons = [...document.querySelectorAll("button")].map((b) => b.textContent);
  assert.deepEqual(buttons, ["Stop this ticket"]);
  assert.equal([...document.querySelectorAll("a")].find((a) => a.textContent === "the ticket's file")?.getAttribute("href"), "https://github.com/o/work/blob/HEAD/tickets/q2.md");
  un();
});

test("?edit opens the page editing, in place, with the form's Save and Cancel", async () => {
  dom.reconfigure({ url: "http://localhost/tickets/d1?edit" });
  const un = m.mount("view", { ticket: draft() });
  assert.ok(area(), "the form is open");
  assert.match(document.body.textContent!, /← Tickets/);
  assert.ok([...document.querySelectorAll("button")].some((b) => b.textContent === "Save as draft"));
  un();
  dom.reconfigure({ url: "http://localhost/tickets/d1" });
});
