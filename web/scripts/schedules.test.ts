// The Recurring section of the board, a schedule's page, and the schedule form (jsdom, a stubbed fetch).
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";
import { SCHEDULES } from "./instance-fixture.ts";

const dom = new JSDOM("<!doctype html><body><div id=root></div></body>", { url: "http://localhost/tickets", pretendToBeVisual: true });
for (const k of ["window", "document", "navigator", "HTMLElement", "HTMLTextAreaElement", "HTMLInputElement", "HTMLSelectElement", "Node", "KeyboardEvent", "MutationObserver", "MouseEvent", "location", "history", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame", "Event", "PopStateEvent", "sessionStorage"]) {
  Object.defineProperty(globalThis, k, { value: (dom.window as never as Record<string, unknown>)[k], configurable: true, writable: true });
}
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
const win = dom.window as unknown as Window & typeof globalThis;
win.scrollTo = () => {};

type Mod = {
  act: (f: () => void | Promise<void>) => Promise<void> | void;
  mount: (which: "board" | "page" | "form", props: unknown) => () => void;
};
let m: Mod;
const channels: MessageChannel[] = [];

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-schedules-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/schedules.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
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

after(() => {
  for (const c of channels) {
    c.port1.close();
    c.port2.close();
  }
  dom.window.close();
});

/** What the page posted: path and body. */
const posted: { path: string; body: Record<string, unknown> }[] = [];
let refuse: string | undefined;
globalThis.fetch = (async (input: string, init?: RequestInit) => {
  const json = (status: number, b: unknown) => new Response(JSON.stringify(b), { status, headers: { "Content-Type": "application/json" } });
  if (String(input).endsWith("/api/session")) return json(200, { token: "t" });
  posted.push({ path: String(input), body: JSON.parse(String(init?.body ?? "{}")) });
  return refuse ? json(422, { error: refuse, tool: "regisseur" }) : json(200, { ok: true });
}) as typeof fetch;

const CHOICES = { roles: [{ role: "worker", repos: ["example/app"], delivers: "pull-request" }, { role: "lead", repos: ["example/app"], delivers: "messages" }] };
const list = { tickets: [], choices: CHOICES };
const button = (name: string) => [...document.querySelectorAll("button")].find((b) => b.textContent === name) as HTMLButtonElement | undefined;
const click = (el: Element | null | undefined) => m.act(() => void (el as HTMLElement).click());
const typeInto = (id: string, v: string) =>
  m.act(() => {
    const el = document.getElementById(id) as HTMLInputElement | HTMLTextAreaElement;
    const proto = el instanceof win.HTMLTextAreaElement ? win.HTMLTextAreaElement.prototype : el instanceof win.HTMLSelectElement ? win.HTMLSelectElement.prototype : win.HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, v);
    el.dispatchEvent(new win.Event(el instanceof win.HTMLSelectElement ? "change" : "input", { bubbles: true }));
  });
const settle = () => m.act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const loaded = (data: unknown) => ({ data, loading: false }) as never;

test("the board has a Recurring section with a row per schedule, and none without schedules", () => {
  const without = m.mount("board", { state: loaded(list), schedules: loaded([]) });
  assert.ok(!document.body.textContent!.includes("Recurring"));
  assert.ok(button("New schedule") && button("New ticket"), "New schedule is beside New ticket");
  without();
  const un = m.mount("board", { state: loaded(list), schedules: loaded(SCHEDULES) });
  const rows = [...document.querySelectorAll('ul[aria-labelledby="recurring-h"] > li')];
  assert.equal(rows.length, 2);
  const text = document.body.textContent!;
  assert.match(text, /Recurring\s*\(2\)/);
  // Sorted by name; the first is the paused one.
  assert.match(rows[0].textContent!, /dependency-sweep/);
  assert.match(rows[0].textContent!, /paused/);
  assert.ok(!/next run/.test(rows[0].textContent!), "a paused one has no next run");
  assert.match(rows[1].textContent!, /quality-check.*weekdays at 07:00 UTC.*next run/);
  assert.ok(!/paused/.test(rows[1].textContent!));
  assert.equal(rows[1].querySelector("a")?.getAttribute("href"), "/tickets/schedules/quality-check");
  un();
});

test("New schedule writes through the API with its cron in words as it is typed", async () => {
  posted.length = 0;
  const un = m.mount("board", { state: loaded(list), schedules: loaded([]) });
  await click(button("New schedule"));
  assert.ok(document.querySelector('form[aria-label="Schedule"]'));
  assert.match(document.body.textContent!, /New schedule/);
  await typeInto("nt-title", "Check {date}");
  await typeInto("nt-cron", "30 6 * * 1-5");
  assert.equal(document.getElementById("nt-when")?.textContent, "weekdays at 06:30 UTC");
  await typeInto("nt-tz", "Europe/Paris");
  assert.equal(document.getElementById("nt-when")?.textContent, "weekdays at 06:30 Europe/Paris");
  await typeInto("nt-state", "draft");
  await typeInto("nt-followed", "lead");
  await typeInto("nt-role", "worker");
  await typeInto("nt-text", "Look at {date}.");
  // Only the schedule's fields and the template's: no Queue, no Save as draft.
  assert.ok(!button("Queue") && !button("Save as draft"));
  await click(button("Save"));
  await settle();
  assert.deepEqual(posted, [{ path: "/api/schedules", body: { name: "check-date", title: "Check {date}", text: "Look at {date}.", role: "worker", cron: "30 6 * * 1-5", tz: "Europe/Paris", state: "draft", followed_by: "lead" } }]);
  assert.ok(!document.querySelector("form"), "the form closes");
  un();
});

test("a cron that isn't five fields is refused before it is sent, and regisseur's reason is shown", async () => {
  posted.length = 0;
  const un = m.mount("board", { state: loaded(list), schedules: loaded([]) });
  await click(button("New schedule"));
  await typeInto("nt-title", "Bad");
  await typeInto("nt-cron", "0 7 * *");
  await typeInto("nt-role", "worker");
  await click(button("Save"));
  assert.match(document.body.textContent!, /the cron has five fields/);
  assert.equal(posted.length, 0);
  await typeInto("nt-cron", "99 7 * * *");
  refuse = "schedule bad: cron \"99 7 * * *\": minute out of range";
  await click(button("Save"));
  await settle();
  assert.match(document.body.textContent!, /minute out of range/);
  refuse = undefined;
  un();
});

test("a schedule's page: title, facts, actions, the template rendered, and its runs newest first with their reasons", () => {
  const un = m.mount("page", { name: "quality-check", state: loaded(SCHEDULES), choices: CHOICES });
  assert.equal(document.querySelector("h2")?.textContent, "Quality check {date}");
  const facts = document.querySelector('[aria-label="Facts"]')!.textContent!;
  for (const t of ["weekdays at 07:00 UTC", "zone UTC", "runs are made queued", "followed by lead", "next run"]) assert.ok(facts.includes(t), t);
  for (const w of ["Edit", "Pause", "Delete"]) assert.ok(button(w), w);
  assert.ok(!button("Resume"));
  assert.ok(document.querySelector('[aria-label="The template"] strong'), "the template is rendered as Markdown");
  assert.ok(document.querySelector('[aria-label="The template"] li'));
  const runs = [...document.querySelectorAll('ul[aria-labelledby="runs-h"] > li')];
  assert.deepEqual(runs.map((r) => r.querySelector("a")?.getAttribute("href")), ["/messages/quality-check-20261201-0700", "/messages/quality-check-20261130-0700", "/messages/quality-check-20261127-0700", "/messages/quality-check-20261126-0700"]);
  assert.match(runs[0].textContent!, /in-flight/);
  assert.match(runs[1].textContent!, /done.*nothing to do: all 40 samples match|nothing to do: all 40 samples match.*done/s);
  assert.match(runs[2].textContent!, /merged/);
  assert.match(runs[3].textContent!, /cancelled/);
  assert.equal(document.querySelector('a[href="/tickets"]')?.textContent, "← Tickets");
  un();
  const none = m.mount("page", { name: "dependency-sweep", state: loaded(SCHEDULES), choices: CHOICES });
  assert.match(document.body.textContent!, /No runs yet/);
  assert.match(document.body.textContent!, /paused/);
  assert.ok(button("Resume") && !button("Pause"));
  none();
  const gone = m.mount("page", { name: "nope", state: loaded(SCHEDULES) });
  assert.match(document.body.textContent!, /No such schedule/);
  gone();
});

test("Pause, Resume and Delete (after a confirmation) write through the API", async () => {
  posted.length = 0;
  let un = m.mount("page", { name: "quality-check", state: loaded(SCHEDULES), choices: CHOICES });
  await click(button("Pause"));
  await settle();
  assert.deepEqual(posted.pop(), { path: "/api/schedules/quality-check/pause", body: {} });
  un();
  un = m.mount("page", { name: "dependency-sweep", state: loaded(SCHEDULES), choices: CHOICES });
  await click(button("Resume"));
  await settle();
  assert.deepEqual(posted.pop(), { path: "/api/schedules/dependency-sweep/resume", body: {} });
  // Delete asks first; Keep it leaves it.
  await click(button("Delete"));
  assert.ok(document.querySelector('[role="alertdialog"]'));
  assert.equal(posted.length, 0);
  await click(button("Keep it"));
  assert.ok(!document.querySelector('[role="alertdialog"]'));
  await click(button("Delete"));
  await click(button("Delete it"));
  await settle();
  assert.deepEqual(posted.pop(), { path: "/api/schedules/dependency-sweep/delete", body: {} });
  assert.equal(location.pathname, "/tickets", "back to the board");
  un();
});

test("Edit turns the page into the form with the schedule's fields, its name fixed, and Save writes it all", async () => {
  posted.length = 0;
  const un = m.mount("page", { name: "quality-check", state: loaded(SCHEDULES), choices: CHOICES });
  await click(button("Edit"));
  assert.equal((document.getElementById("nt-id") as HTMLInputElement).readOnly, true);
  assert.equal((document.getElementById("nt-cron") as HTMLInputElement).value, "0 7 * * 1-5");
  assert.equal((document.getElementById("nt-tz") as HTMLInputElement).value, "UTC");
  assert.equal((document.getElementById("nt-state") as HTMLSelectElement).value, "queued");
  assert.equal((document.getElementById("nt-followed") as HTMLSelectElement).value, "lead");
  assert.equal(document.getElementById("nt-when")?.textContent, "weekdays at 07:00 UTC");
  assert.match((document.getElementById("nt-text") as HTMLTextAreaElement).value, /lint warnings/);
  await typeInto("nt-cron", "0 8 * * *");
  await click(button("Save"));
  await settle();
  assert.equal(posted.length, 1);
  assert.equal(posted[0].path, "/api/schedules");
  assert.equal(posted[0].body.name, "quality-check");
  assert.equal(posted[0].body.cron, "0 8 * * *");
  assert.equal(posted[0].body.repo, "example/app");
  assert.equal(posted[0].body.followed_by, "lead");
  un();
});
