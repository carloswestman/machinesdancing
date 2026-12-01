// The time bar's two menus in a DOM (jsdom): they open, close and pick with the keyboard, and focus
// comes back to the control. The components are built with vite, like the render test.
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
const win = dom.window as unknown as Window & typeof globalThis;

type Mod = { act: (f: () => void) => void; mount: (which: "speed" | "day", props: unknown) => () => void };
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-controls-"));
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

const WALL = Date.parse("2026-12-01T10:00:00Z");
const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
const key = (el: Element, k: string) => m.act(() => void el.dispatchEvent(new win.KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })));
/** What a browser does for Enter or Space on a button. */
const press = (el: Element, k: "Enter" | " ") => {
  key(el, k);
  m.act(() => void (el as HTMLElement).click());
};
const menu = () => document.querySelector('[role="menu"]');

test("speed: opens with Enter, Space or Down; arrows move; Enter picks; focus returns to the pill", () => {
  for (const open of ["Enter", " ", "ArrowDown"] as const) {
    const picked: number[] = [];
    const un = m.mount("speed", { speed: 600, onPick: (s: number) => picked.push(s) });
    const pill = q<HTMLButtonElement>("button");
    assert.equal(pill.textContent?.includes("600×"), true);
    assert.equal(pill.getAttribute("aria-expanded"), "false");
    pill.focus();
    if (open === "ArrowDown") key(pill, open);
    else press(pill, open);
    assert.ok(menu(), `opened by ${open}`);
    assert.equal(pill.getAttribute("aria-expanded"), "true");
    const items = [...document.querySelectorAll('[role="menuitemradio"]')];
    assert.equal(items.length, 5);
    // A browser can't focus what is `visibility: hidden`, and jsdom doesn't care: so check it was never so.
    const pop = menu() as HTMLElement;
    assert.notEqual(pop.style.visibility, "hidden");
    assert.notEqual(win.getComputedStyle(pop).visibility, "hidden");
    assert.ok(pop.contains(document.activeElement), "focus is inside the menu once it opens");
    assert.match(items[3].textContent ?? "", /3600×\s*1 h\/s/);
    assert.equal(items[2].getAttribute("aria-checked"), "true");
    assert.equal(document.activeElement, items[2], "focus starts on the current speed");
    key(items[2], "ArrowDown");
    assert.equal(document.activeElement, items[3]);
    key(items[3], "ArrowDown");
    assert.equal(document.activeElement, items[4]);
    key(items[4], "ArrowUp");
    key(items[3], "ArrowUp");
    key(items[2], "ArrowUp");
    assert.equal(document.activeElement, items[1]);
    press(items[1], "Enter");
    assert.deepEqual(picked, [60]);
    assert.equal(menu(), null);
    assert.equal(document.activeElement, pill);
    un();
  }
});

test("speed: Esc closes and gives focus back; a press outside closes", () => {
  const un = m.mount("speed", { speed: 1, onPick: () => {} });
  const pill = q<HTMLButtonElement>("button");
  pill.focus();
  press(pill, "Enter");
  const first = document.activeElement as HTMLElement;
  assert.equal(first.getAttribute("aria-checked"), "true");
  key(first, "Escape");
  assert.equal(menu(), null);
  assert.equal(document.activeElement, pill);
  press(pill, "Enter");
  assert.ok(menu());
  m.act(() => void document.body.dispatchEvent(new win.Event("pointerdown", { bubbles: true })));
  assert.equal(menu(), null);
  un();
});

test("day: the arrows step; › from yesterday goes to the last 24 hours and is then disabled", () => {
  const picks: (string | undefined)[] = [];
  let day: string | undefined = "2026-11-30";
  const un = m.mount("day", { day, wall: WALL, onPick: (d: string | undefined) => picks.push(d) });
  assert.equal(q('[aria-haspopup="dialog"]').textContent, "Mon 30 Nov");
  m.act(() => void q('[aria-label="Next day"]').click());
  m.act(() => void q('[aria-label="Previous day"]').click());
  assert.deepEqual(picks, [undefined, "2026-11-29"]);
  un();
  day = undefined;
  const un2 = m.mount("day", { day, wall: WALL, onPick: () => {} });
  assert.equal(q('[aria-haspopup="dialog"]').textContent, "Last 24 hours");
  assert.equal(q<HTMLButtonElement>('[aria-label="Next day"]').disabled, true);
  un2();
});

test("day: the calendar opens on the day, arrows and Page keys move, Enter picks, Esc closes", () => {
  const picks: (string | undefined)[] = [];
  const un = m.mount("day", { day: "2026-11-30", wall: WALL, onPick: (d: string | undefined) => picks.push(d) });
  const label = q<HTMLButtonElement>('[aria-haspopup="dialog"]');
  label.focus();
  press(label, "Enter");
  assert.ok(document.querySelector('[role="dialog"]'));
  assert.equal((document.activeElement as HTMLElement).dataset.day, "2026-11-30");
  assert.match(document.querySelector('[role="dialog"]')!.textContent ?? "", /Last 24 hours/);
  assert.equal(document.querySelector('[role="columnheader"]')?.textContent, "Mo");
  assert.equal(q('[data-day="2026-11-30"]').getAttribute("aria-pressed"), "true");
  key(document.activeElement!, "ArrowLeft");
  assert.equal((document.activeElement as HTMLElement).dataset.day, "2026-11-29");
  key(document.activeElement!, "PageUp");
  assert.equal((document.activeElement as HTMLElement).dataset.day, "2026-10-29");
  key(document.activeElement!, "PageDown");
  key(document.activeElement!, "PageDown");
  assert.equal((document.activeElement as HTMLElement).dataset.day, "2026-12-01", "never past today");
  assert.equal(q<HTMLButtonElement>('[data-day="2026-12-01"]').getAttribute("aria-current"), "date");
  assert.equal(q<HTMLButtonElement>('[data-day="2026-12-02"]').disabled, true);
  key(document.activeElement!, "ArrowLeft");
  press(document.activeElement!, "Enter");
  assert.deepEqual(picks, ["2026-11-30"]);
  assert.equal(document.querySelector('[role="dialog"]'), null);
  assert.equal(document.activeElement, label);
  press(label, "Enter");
  key(document.activeElement!, "Escape");
  assert.equal(document.querySelector('[role="dialog"]'), null);
  assert.equal(document.activeElement, label);
  press(label, "Enter");
  m.act(() => void [...document.querySelectorAll<HTMLElement>("[role=dialog] button")].find((b) => b.textContent?.includes("Last 24 hours"))!.click());
  assert.deepEqual(picks, ["2026-11-30", undefined]);
  assert.equal(document.activeElement, label);
  un();
});

test("a menu closes when the page scrolls", () => {
  const un = m.mount("speed", { speed: 600, onPick: () => {} });
  press(q("button"), "Enter");
  assert.ok(menu());
  m.act(() => void document.dispatchEvent(new win.Event("scroll")));
  assert.equal(menu(), null);
  un();
});
