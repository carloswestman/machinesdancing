// Avatars in the thread, the members line and the Messages list; only the human's bubble is tinted (jsdom).
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";
import { avatarSpec } from "../src/avatar.ts";
import { regisseurMark, humanBubble, workerTile, leadTiles } from "../src/style/tokens.ts";

const dom = new JSDOM("<!doctype html><body><div id=root></div></body>", { pretendToBeVisual: true });
for (const k of ["window", "document", "navigator", "HTMLElement", "HTMLTextAreaElement", "HTMLInputElement", "KeyboardEvent", "MouseEvent", "location", "history", "Node", "MutationObserver", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame"]) {
  Object.defineProperty(globalThis, k, { value: (dom.window as never as Record<string, unknown>)[k], configurable: true, writable: true });
}
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
const win = dom.window as unknown as Window & typeof globalThis;
(win.HTMLElement.prototype as { scrollIntoView: () => void }).scrollIntoView = () => {};

type W = { choices?: { roles: { role: string; delivers?: string }[] }; tickets?: { ticket: string; agents?: { vm: string; role: string }[] }[] };
type Mod = {
  mountChat: (m: unknown[], w?: W, t?: string) => () => void;
  continues: (items: unknown[], i: number) => boolean;
  mountMembers: (r: unknown, w?: W) => () => void;
  mountList: (i: unknown[], w?: W) => () => void;
};
let m: Mod;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-avatars-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/avatars.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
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



const world: W = {
  choices: { roles: [{ role: "worker", delivers: "pull-request" }, { role: "lead", delivers: "messages" }] },
  tickets: [{ ticket: "demo", agents: [{ vm: "a1b2c3d4", role: "worker" }] }, { ticket: "lead-demo", agents: [{ vm: "e5f6a7b8", role: "lead" }] }],
};
const msg = (id: string, from: string, o = {}) => ({ id, at: `2026-12-01T09:3${id}:00Z`, from, to: "room:ticket:demo", type: "progress", body: { text: `hi from ${from}` }, ...o });
const rgb = (hex: string) => {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
};
const avatars = (root: ParentNode = document) => [...root.querySelectorAll<SVGElement>("svg[data-avatar]")];

test("the thread: an avatar in its own column left of each agent bubble (26 px); none for the human's bubble; the system has the chessboard", () => {
  const un = m.mountChat([msg("1", "worker:a1b2c3d4"), msg("2", "lead:e5f6a7b8"), msg("3", "human", { to: "worker:a1b2c3d4", type: "note" }), msg("4", "system", { to: "human" })], world);
  const arts = [...document.querySelectorAll("article")];
  assert.equal(arts.length, 4);
  // The avatar is beside the bubble (a sibling in the row), not inside it.
  for (const a of arts) assert.equal(avatars(a).length, 0, "nothing inside a bubble");
  const [w, l, h, s] = arts.map((a) => avatars(a.parentElement!));
  assert.equal(arts[0].previousElementSibling, w[0], "in its own column, to the left");
  assert.equal(w.length, 1);
  assert.equal(w[0].getAttribute("width"), "26");
  assert.equal(w[0].getAttribute("shape-rendering"), "crispEdges");
  assert.equal(w[0].getAttribute("data-seed"), "demo", "seeded from the ticket, not the VM");
  assert.equal(w[0].getAttribute("data-kind"), "pull-request");
  assert.equal(w[0].querySelector("rect")!.getAttribute("fill"), workerTile);
  assert.equal(l[0].getAttribute("data-seed"), "lead-demo");
  assert.equal(l[0].getAttribute("data-kind"), "messages");
  assert.ok(leadTiles.some((t) => t.tile === l[0].querySelector("rect")!.getAttribute("fill")), "a two-colour tile");
  assert.equal(h.length, 0, "the human's own bubble has none");
  assert.equal(s.length, 1, "the system has the chessboard");
  assert.equal(arts[3].previousElementSibling, s[0]);
  assert.equal(s[0].getAttribute("data-avatar"), "system");
  assert.equal(s[0].getAttribute("aria-label"), "system");
  assert.equal(s[0].getAttribute("role"), "img");
  assert.equal(s[0].getAttribute("viewBox"), "0 0 12 12");
  assert.equal(s[0].getAttribute("width"), "26");
  assert.equal(s[0].getAttribute("shape-rendering"), "crispEdges");
  assert.ok(s[0].getAttribute("class")!.includes("h-5 w-5"));
  // An accessible name, and no legend or help text anywhere.
  assert.equal(w[0].getAttribute("aria-label"), "worker demo");
  assert.equal(l[0].getAttribute("aria-label"), "lead lead-demo");
  assert.equal(document.querySelectorAll("title, desc, [title*='avatar' i], details").length, 0);
  // The pattern is the avatar's spec.
  const spec = avatarSpec("demo", "pull-request");
  assert.equal(w[0].querySelectorAll("rect").length - 1, spec.cells.flat().filter(Boolean).length);
  un();
});

test("only the human's bubble is tinted; agents' and the system's are the neutral panel", () => {
  const un = m.mountChat([msg("1", "worker:a1b2c3d4"), msg("2", "human", { type: "note" }), msg("3", "system", { to: "human" })], world);
  const [w, h, s] = [...document.querySelectorAll<HTMLElement>("article")];
  assert.equal(h.style.backgroundColor, rgb(humanBubble.fill));
  assert.equal(h.style.borderColor, rgb(humanBubble.border));
  for (const a of [w, s]) {
    assert.equal(a.style.backgroundColor, "");
    assert.ok(a.className.includes("bg-panel"));
  }
  un();
});

test("a waiting question keeps its glow, with the avatar beside it", () => {
  const un = m.mountChat([msg("1", "worker:a1b2c3d4", { type: "question", body: { text: "which?" } })], world);
  const a = document.querySelector<HTMLElement>("article")!;
  assert.ok(a.style.getPropertyValue("--glow") !== "transparent" && a.style.getPropertyValue("--glow") !== "");
  assert.equal(avatars(a.parentElement!).length, 1);
  un();
});

test("a VM that is on no ticket any more takes the conversation's ticket, and a restart keeps the avatar", () => {
  const un = m.mountChat([msg("1", "worker:00000000")], world, "demo");
  assert.equal(avatars()[0].getAttribute("data-seed"), "demo");
  un();
  const moved: W = { ...world, tickets: [{ ticket: "demo", agents: [{ vm: "99999999", role: "worker" }] }] };
  const un2 = m.mountChat([msg("1", "worker:99999999")], moved);
  assert.equal(avatars()[0].getAttribute("data-seed"), "demo");
  un2();
});

test("the members line: an avatar of 18 px before each member, the words as before", () => {
  const room = { name: "ticket:demo", members: { "worker:a1b2c3d4": { post: ["progress"] }, human: { post: ["note"] }, "lead:e5f6a7b8": {} } };
  const un = m.mountMembers(room, world);
  assert.equal(document.querySelector("p")!.textContent, "worker · you · lead (reads)");
  const a = avatars();
  assert.deepEqual(a.map((x) => x.getAttribute("width")), ["18", "18", "18"]);
  assert.deepEqual(a.map((x) => x.getAttribute("data-avatar")), ["agent", "human", "agent"]);
  assert.equal(a[1].getAttribute("aria-label"), "you");
  assert.ok(a[1].querySelector("circle"), "the human is a circle");
  un();
});

test("the Messages list: each row has its agent's avatar (28 px), by what its role delivers", () => {
  const conv = (key: string, role?: string) => ({ key, id: key, title: key, role, ticket: { ticket: key }, closed: false, waiting: false });
  const un = m.mountList([conv("demo", "worker"), conv("lead-demo", "lead"), conv("plain")], world);
  const a = avatars();
  assert.equal(a.length, 2, "a row without a role has none");
  assert.deepEqual(a.map((x) => x.getAttribute("width")), ["28", "28"]);
  assert.deepEqual(a.map((x) => x.getAttribute("data-kind")), ["pull-request", "messages"]);
  assert.deepEqual(a.map((x) => x.getAttribute("data-seed")), ["demo", "lead-demo"]);
  un();
});

const rows = () => [...document.querySelectorAll<HTMLElement>("li[data-msg]")];

test("one avatar per run: three messages from one worker give one avatar, the others keep the column empty", () => {
  const un = m.mountChat([msg("1", "worker:a1b2c3d4"), msg("2", "worker:a1b2c3d4"), msg("3", "worker:a1b2c3d4")], world);
  const r = rows();
  assert.equal(avatars().length, 1);
  assert.equal(avatars(r[0]).length, 1);
  for (const x of r.slice(1)) {
    const spacer = x.firstElementChild!;
    assert.equal(spacer.tagName.toLowerCase(), "span");
    assert.ok(spacer.className.includes("h-5") && spacer.className.includes("md:h-[26px]"), "the same size as the avatar's");
    assert.equal(spacer.nextElementSibling!.tagName.toLowerCase(), "article");
  }
  un();
});

test("a worker, lead, worker sequence gives three avatars", () => {
  const un = m.mountChat([msg("1", "worker:a1b2c3d4"), msg("2", "lead:e5f6a7b8"), msg("3", "worker:a1b2c3d4")], world);
  assert.equal(avatars().length, 3);
  un();
});

test("a run ends at an event line, and at the system; the avatar is 20 px on a phone and 26 px from md up", () => {
  const w = (id: string, k = "message"): unknown => ({ kind: k, time: 0, m: msg(id, "worker:a1b2c3d4") });
  assert.equal(m.continues([w("1"), w("2")], 1), true);
  assert.equal(m.continues([w("1"), { kind: "event", row: {}, time: 0 }, w("2")], 2), false);
  assert.equal(m.continues([w("1")], 0), false);
  const un = m.mountChat([msg("1", "worker:a1b2c3d4")], world);
  const cls = avatars()[0].getAttribute("class")!;
  assert.ok(cls.includes("h-5 w-5") && cls.includes("md:h-[26px] md:w-[26px]"), cls);
  assert.ok(rows()[0].className.includes("gap-1.5") && rows()[0].className.includes("md:gap-2"));
  un();
});

test("the system's chessboard: dark tile, eight light squares from the tokens, top-left light; once per run", () => {
  const un = m.mountChat([msg("1", "system", { to: "human" }), msg("2", "system", { to: "human" }), msg("3", "worker:a1b2c3d4")], world);
  const r = rows();
  assert.equal(avatars().filter((a) => a.getAttribute("data-avatar") === "system").length, 1);
  const svg = avatars(r[0])[0];
  assert.equal(avatars(r[1]).length, 0);
  assert.equal(r[1].firstElementChild!.tagName.toLowerCase(), "span", "the column stays empty");
  const [tile, ...sq] = [...svg.querySelectorAll("rect")].filter((x) => !x.closest("clipPath"));
  assert.equal(tile.getAttribute("fill"), regisseurMark.dark);
  assert.equal(tile.getAttribute("rx"), String(12 * 0.22));
  assert.equal(sq.length, 8);
  assert.ok(sq.some((x) => x.getAttribute("x") === "0" && x.getAttribute("y") === "0"), "top-left is light");
  assert.ok(sq.every((x) => x.parentElement!.getAttribute("fill") === regisseurMark.light && (+x.getAttribute("x")! / 3 + +x.getAttribute("y")! / 3) % 2 === 0));
  assert.equal(svg.querySelectorAll("title, desc").length, 0);
  un();
});

test("the members line never shows the chessboard", () => {
  const room = { name: "ticket:demo", members: { system: { post: ["progress"] }, "worker:a1b2c3d4": {} } };
  const un = m.mountMembers(room, world);
  assert.equal(document.querySelectorAll("[data-avatar=system]").length, 0);
  un();
});
