// Post and Edit on a proposed review, in a DOM (jsdom): shown only when the instance turns post_reviews on.
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";

const dom = new JSDOM("<!doctype html><body><div id=root></div></body>", { pretendToBeVisual: true, url: "http://localhost/review" });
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
  const out = mkdtempSync(join(tmpdir(), "web-review-post-"));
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


const PR = "https://github.com/o/r/pull/3";
const proposal = (o: object = {}) => ({ id: "01P", at: "2026-12-04T10:00:00Z", from: "lead:vL", to: "room:ticket:lead-1", type: "propose-review", body: { pull_request: PR, commit: "a1b2c3d4e5f6", verdict: "changes", text: "Please fix the zoom.", ...o } });
const worker = { ticket: "w-1", state: "review", pull_request: PR } as never;
const text = () => document.body.textContent ?? "";
const buttons = (label: string) => [...document.querySelectorAll("button")].filter((b) => b.textContent === label) as HTMLButtonElement[];
const flush = () => m.act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const reviews = (o: object = {}) => ({ enabled: true, tickets: [worker], posted: {}, post: async () => {}, ...o });

test("Post and Edit are shown with post_reviews, and Copy and open the pull request without", () => {
  let un = m.mount("chat", { messages: [proposal()], reviews: reviews() });
  assert.equal(buttons("Post").length, 1);
  assert.equal(buttons("Edit").length, 1);
  assert.equal(buttons("Copy and open the pull request").length, 0);
  un();
  un = m.mount("chat", { messages: [proposal()], reviews: reviews({ enabled: false }) });
  assert.equal(buttons("Post").length + buttons("Edit").length, 0);
  assert.equal(buttons("Copy and open the pull request").length, 1);
  un();
  un = m.mount("chat", { messages: [proposal()] });
  assert.equal(buttons("Post").length, 0);
  assert.equal(buttons("Copy and open the pull request").length, 1);
  un();
});

test("Post is not offered when the ticket isn't in review, or a later proposal replaced it", () => {
  let un = m.mount("chat", { messages: [proposal()], reviews: reviews({ tickets: [{ ...(worker as object), state: "in-flight" }] }) });
  assert.equal(buttons("Post").length, 0);
  un();
  un = m.mount("chat", { messages: [proposal(), { ...proposal({ text: "Second look." }), id: "01Q" }], reviews: reviews() });
  assert.equal(buttons("Post").length, 1, "only the latest");
  un();
});

test("Post sends the ticket, the proposal, the verdict and the text, and then the proposal is posted", async () => {
  const sent: unknown[][] = [];
  const un = m.mount("chat", { messages: [proposal()], reviews: reviews({ post: async (...a: unknown[]) => void sent.push(a) }) });
  await m.act(() => void buttons("Post")[0].click());
  await flush();
  assert.deepEqual(sent, [["w-1", "01P", "changes", "Please fix the zoom."]]);
  assert.match(text(), /posted/);
  assert.match(text(), /Posted on GitHub as regisseur's App: changes requested/);
  assert.equal(buttons("Post").length + buttons("Edit").length, 0, "no buttons once posted");
  un();
});

test("Edit changes the text and the verdict in place, then Post sends them", async () => {
  const sent: unknown[][] = [];
  const un = m.mount("chat", { messages: [proposal()], reviews: reviews({ post: async (...a: unknown[]) => void sent.push(a) }) });
  await m.act(() => void buttons("Edit")[0].click());
  const area = document.querySelector("textarea") as HTMLTextAreaElement;
  assert.equal(area.value, "Please fix the zoom.");
  await m.act(() => {
    const set = Object.getOwnPropertyDescriptor(win.HTMLTextAreaElement.prototype, "value")!.set!;
    set.call(area, "Fine, one nit.");
    area.dispatchEvent(new win.Event("input", { bubbles: true }));
    const radio = document.querySelector('input[value="comment"]') as HTMLInputElement;
    radio.click();
  });
  await m.act(() => void buttons("Post")[0].click());
  await flush();
  assert.deepEqual(sent, [["w-1", "01P", "comment", "Fine, one nit."]]);
  assert.match(text(), /as you edited it/);
  un();
});

test("an empty edited text can't be posted, and Cancel puts the lead's text back", async () => {
  const un = m.mount("chat", { messages: [proposal()], reviews: reviews() });
  await m.act(() => void buttons("Edit")[0].click());
  const area = document.querySelector("textarea") as HTMLTextAreaElement;
  await m.act(() => {
    Object.getOwnPropertyDescriptor(win.HTMLTextAreaElement.prototype, "value")!.set!.call(area, "  ");
    area.dispatchEvent(new win.Event("input", { bubbles: true }));
  });
  assert.equal(buttons("Post")[0].disabled, true);
  await m.act(() => void buttons("Cancel")[0].click());
  assert.equal(document.querySelector("textarea"), null);
  assert.match(text(), /Please fix the zoom\./);
  un();
});

test("regisseur's refusal is shown under the button, with the copy fallback", async () => {
  const un = m.mount("chat", { messages: [proposal()], reviews: reviews({ post: async () => { throw Object.assign(new Error("the pull request has moved on since the review"), {}); } }) });
  await m.act(() => void buttons("Post")[0].click());
  await flush();
  assert.match(text(), /the pull request has moved on since the review/);
  assert.equal(buttons("Post").length, 1, "it may be tried again");
  assert.equal(buttons("Copy and open the pull request").length, 1);
  un();
});

test("a proposal already posted shows posted with its verdict, from the events", () => {
  const un = m.mount("chat", { messages: [proposal()], reviews: reviews({ posted: { "01P": { verdict: "approve", edited: true, url: "https://github.com/o/r/pull/3#pullrequestreview-9" } } }) });
  assert.match(text(), /posted/);
  assert.match(text(), /Posted on GitHub as regisseur's App, as you edited it: approve/);
  assert.equal(buttons("Post").length, 0);
  assert.equal(document.querySelector('a[href$="pullrequestreview-9"]')?.textContent, "Open the review");
  un();
});
