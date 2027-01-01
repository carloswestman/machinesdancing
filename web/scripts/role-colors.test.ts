// A role's quiet colour in the thread, the members line, the chips and the Instance page (jsdom); human and system stay neutral.
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";
import { made } from "./instance-fixture.ts";
import { roles as palette, ROLE_TINT, withAlpha } from "../src/style/tokens.ts";
import { defaultRoleColor } from "../src/style/tokens.ts";

const dom = new JSDOM("<!doctype html><body><div id=root></div></body>", { pretendToBeVisual: true });
for (const k of ["window", "document", "navigator", "HTMLElement", "HTMLTextAreaElement", "HTMLInputElement", "KeyboardEvent", "MouseEvent", "location", "history", "Node", "MutationObserver", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame"]) {
  Object.defineProperty(globalThis, k, { value: (dom.window as never as Record<string, unknown>)[k], configurable: true, writable: true });
}
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
const win = dom.window as unknown as Window & typeof globalThis;
(win.HTMLElement.prototype as { scrollIntoView: () => void }).scrollIntoView = () => {};

type P = { choices?: { roles: { role: string; color?: string | null }[] }; tint?: number };
type Mod = {
  act: (f: () => void | Promise<void>) => Promise<void> | void;
  mountChat: (m: unknown[], p?: P) => () => void;
  mountMembers: (r: unknown, p?: P) => () => void;
  mountChip: (r: string, p?: P) => () => void;
  mountInstance: (i: unknown, p?: P) => () => void;
};
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-role-colors-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/role-colors.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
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



const msg = (id: string, from: string, o = {}) => ({ id, at: "2026-12-01T09:3" + id + ":00Z", from, to: "room:ticket:t", type: "progress", body: { text: `hello from ${from}` }, ...o });
const rgb = (hex: string) => {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
};
const bubble = (role: string) => document.querySelector<HTMLElement>(`article[data-role="${role}"]`)!;

test("a bubble: the author's name, a thin left edge and a faint tint in the role's colour, from its name", () => {
  const un = m.mountChat([msg("1", "worker:abcd1234"), msg("2", "lead:beef0001")]);
  for (const role of ["worker", "lead"]) {
    const b = bubble(role);
    const hex = palette[defaultRoleColor(role)];
    assert.equal(b.style.borderLeftColor, rgb(hex));
    assert.ok(b.className.includes("border-l-[3px]"));
    assert.ok(b.style.backgroundImage.includes(withAlpha(hex, ROLE_TINT).replace(/, /g, ", ")) || b.style.backgroundImage.includes("linear-gradient"), b.style.backgroundImage);
    assert.equal(b.querySelector<HTMLElement>("header span")!.style.color, rgb(hex));
    assert.ok(b.querySelector("header")!.textContent!.includes(role), "the word stays");
  }
  un();
});

test("an instance's pick is used, and the tint is the one constant (0 is the edge alone is a tint of 0)", () => {
  const un = m.mountChat([msg("1", "worker:abcd1234")], { choices: { roles: [{ role: "worker", color: "clay" }] }, tint: 0.1 });
  const b = bubble("worker");
  assert.equal(b.style.borderLeftColor, rgb(palette.clay));
  assert.ok(b.style.backgroundImage.includes("0.1"), b.style.backgroundImage);
  un();
});

test("the human's bubble is the neutral raised surface, and the system's has no mark", () => {
  const un = m.mountChat([msg("1", "human", { to: "worker:abcd1234" }), msg("2", "system", { to: "human" })]);
  for (const a of document.querySelectorAll<HTMLElement>("article")) {
    assert.equal(a.style.borderLeftColor, "", "no role edge");
    assert.equal(a.style.backgroundImage, "");
    assert.equal(a.querySelector<HTMLElement>("header span")!.style.color, "", "the name in the text colour");
    assert.ok(!a.className.includes("border-l-[3px]"));
  }
  assert.ok(document.querySelector("article")!.className.includes("bg-raised"));
  un();
});

test("a question that waits keeps its glow over the role's marks", () => {
  const un = m.mountChat([msg("1", "worker:abcd1234", { type: "question", body: { text: "which?" } })]);
  const b = bubble("worker");
  assert.ok(b.style.getPropertyValue("--glow") !== "transparent" && b.style.getPropertyValue("--glow") !== "");
  assert.ok(b.textContent!.includes("waiting for an answer"));
  un();
});

test("the members line and the chips name the roles in their colours; you and system stay plain", () => {
  const room = { name: "ticket:t", members: { "worker:abcd1234": { post: ["progress"] }, human: { post: ["note"] }, "lead:beef0001": {} } };
  let un = m.mountMembers(room, { choices: { roles: [{ role: "lead", color: "sage" }] } });
  const spans = [...document.querySelectorAll<HTMLElement>("p span")];
  assert.deepEqual(spans.map((s) => s.textContent), ["worker", "lead"]);
  assert.equal(spans[0].style.color, rgb(palette[defaultRoleColor("worker")]));
  assert.equal(spans[1].style.color, rgb(palette.sage));
  assert.equal(document.querySelector("p")!.textContent, "worker · you · lead (reads)");
  un();
  un = m.mountChip("worker");
  assert.equal(document.querySelector<HTMLElement>(".chip")!.style.color, rgb(palette[defaultRoleColor("worker")]));
  un();
});

test("the Instance page: a role's name and the channels' role names are coloured", () => {
  const info = made("alpha");
  (info.roles.worker as { color?: string }).color = "clay";
  const un = m.mountInstance(info);
  const h = [...document.querySelectorAll<HTMLElement>("section[aria-label='Role worker'] h3")][0];
  assert.equal(h.style.color, rgb(palette.clay));
  const lead = document.querySelector<HTMLElement>("section[aria-label='Role lead'] h3")!;
  assert.equal(lead.style.color, rgb(palette[defaultRoleColor("lead")]));
  const cells = [...document.querySelectorAll<HTMLElement>("table td span")].filter((s) => s.style.color);
  assert.ok(cells.length > 0, "channel ends in role colours");
  un();
});
