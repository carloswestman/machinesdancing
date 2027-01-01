// The header's live pill and the time bar in a DOM (jsdom): the pill goes live, the bar is a plain player
// (Space plays and pauses; the arrows, Home and End do nothing). Built with vite, like the render test.
import test, { before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";

const dom = new JSDOM("<!doctype html><body><div id=root></div></body>", { pretendToBeVisual: true });
const g = globalThis as Record<string, unknown>;
for (const k of ["window", "document", "navigator", "HTMLElement", "Node", "MutationObserver", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame"]) {
  Object.defineProperty(globalThis, k, { value: (dom.window as never as Record<string, unknown>)[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = true;
g.ResizeObserver = class {
  observe() {}
  disconnect() {}
};
const win = dom.window as unknown as Window & typeof globalThis;

type Mod = { act: (f: () => void) => void; mountBar: (which: "pill" | "bar", props: unknown) => () => void };
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-timebar-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": "\"development\"" },
    esbuild: { jsx: "automatic" },
    build: {
      ssr: join(root, "scripts/controls.harness.tsx"),
      outDir: out,
      emptyOutDir: true,
      rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } },
    },
    ssr: { noExternal: true },
  });
  m = await import(join(out, "h.mjs"));
});


const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
const key = (el: Element, k: string) => m.act(() => void el.dispatchEvent(new win.KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })));

test("the header pill: live is a status, not live is a button that goes live, replay is plain", () => {
  let n = 0;
  let un = m.mountBar("pill", { replay: false, past: true, goLive: () => n++ });
  const b = q<HTMLButtonElement>("button");
  assert.equal(b.getAttribute("aria-label"), "Go live");
  assert.match(b.textContent ?? "", /not live/);
  m.act(() => void b.click());
  assert.equal(n, 1);
  un();
  un = m.mountBar("pill", { replay: false, past: false });
  assert.equal(document.querySelector("button"), null);
  assert.equal(q('[role="status"]').textContent?.trim().endsWith("live"), true);
  un();
  un = m.mountBar("pill", { replay: true, past: true });
  assert.equal(document.querySelector("button"), null);
  assert.match(document.body.textContent ?? "", /replay/);
  un();
});

test("the time bar: Space plays and pauses; arrows, Home and End do nothing; no help text", () => {
  const calls: string[] = [];
  const wall = Date.now();
  const mk = (playing: boolean) => ({
    state: { live: false, at: wall - 3600_000, playing, speed: 60, busy: false, view: {} },
    marks: [],
    seek: (...a: unknown[]) => calls.push(`seek ${a}`),
    scrub: () => calls.push("scrub"),
    play: () => calls.push("play"),
    pause: () => calls.push("pause"),
    setSpeed: () => calls.push("speed"),
    goLive: () => calls.push("live"),
    setView: () => calls.push("view"),
  });
  let un = m.mountBar("bar", { time: mk(false) });
  const bar = q('[role="slider"]');
  for (const k of ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"]) key(bar, k);
  assert.deepEqual(calls, []);
  key(bar, " ");
  assert.deepEqual(calls, ["play"]);
  assert.ok(bar.getAttribute("aria-valuetext"), "still says where it is");
  const text = document.body.textContent ?? "";
  assert.ok(!/Not live|Click or drag|Drag the bar/.test(text));
  un();
  calls.length = 0;
  un = m.mountBar("bar", { time: mk(true) });
  key(q('[role="slider"]'), " ");
  assert.deepEqual(calls, ["pause"]);
  un();
  calls.length = 0;
  const live = mk(false);
  live.state = { ...live.state, live: true };
  un = m.mountBar("bar", { time: live });
  key(q('[role="slider"]'), " ");
  assert.deepEqual(calls, ["pause"], "pausing while live is the player's pause");
  const speed = [...document.querySelectorAll("button")].find((b) => b.getAttribute("aria-haspopup") === "menu") as HTMLButtonElement;
  assert.match(speed.textContent ?? "", /^1×/, "live runs in real time");
  assert.equal(speed.disabled, true);
  assert.ok(document.body.textContent?.includes("◷"), "the time is shown live too");
  un();
});

const mkTime = (live: boolean, playing: boolean, calls: string[]) => ({
  state: { live, at: Date.now() - 3600_000, playing, speed: 60, busy: false, view: {} },
  marks: [],
  seek: (...a: unknown[]) => calls.push(`seek ${a.slice(1)}`),
  scrub: () => calls.push("scrub"),
  play: () => calls.push("play"),
  pause: () => calls.push("pause"),
  setSpeed: () => calls.push("speed"),
  goLive: () => calls.push("live"),
  setView: () => calls.push("view"),
});

const click = (bar: HTMLElement, x: number) => {
  const el = bar as HTMLElement & { setPointerCapture?: () => void };
  el.setPointerCapture = () => {};
  el.getBoundingClientRect = () => ({ left: 0, top: 0, right: 1000, bottom: 48, width: 1000, height: 48, x: 0, y: 0, toJSON() {} });
  const ev = (type: string) => new win.MouseEvent(type, { clientX: x, button: 0, bubbles: true, cancelable: true });
  m.act(() => void bar.dispatchEvent(ev("pointerdown")));
  m.act(() => void bar.dispatchEvent(ev("pointerup")));
};

test("a click on the bar seeks paused (or keeps playing if it was playing)", () => {
  const calls: string[] = [];
  let un = m.mountBar("bar", { time: mkTime(false, false, calls) });
  click(q('[role="slider"]'), 300);
  assert.deepEqual(calls, ["seek false"]);
  un();
  calls.length = 0;
  un = m.mountBar("bar", { time: mkTime(false, true, calls) });
  click(q('[role="slider"]'), 300);
  assert.deepEqual(calls, ["seek true"]);
  un();
});

test("the Go live button sits right after Play, goes live in a replay and is disabled live", () => {
  const calls: string[] = [];
  let un = m.mountBar("bar", { time: mkTime(false, false, calls) });
  const btn = q<HTMLButtonElement>('button[aria-label="Go live"]');
  assert.equal(btn.disabled, false);
  assert.equal(btn.previousElementSibling?.getAttribute("aria-label"), "Play");
  m.act(() => void btn.click());
  assert.deepEqual(calls, ["live"]);
  un();
  un = m.mountBar("bar", { time: mkTime(true, false, calls) });
  assert.equal(q<HTMLButtonElement>('button[aria-label="Go live"]').disabled, true);
  un();
});
