// The Instance page, from a made-up `instance` answer, in a DOM (jsdom); and its links and refusals.
import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";
import { JSDOM } from "jsdom";
import { made, SCHEDULES } from "./instance-fixture.ts";
import { cronWords, commitUrl, fileUrl, refusalsByRole, refusalsFor, span, vmRoles } from "../src/instanceView.ts";

const dom = new JSDOM("<!doctype html><body></body>", { pretendToBeVisual: true, url: "http://localhost/i/x/instance" });
for (const k of ["window", "document", "navigator", "HTMLElement", "Node", "MutationObserver", "MouseEvent", "location", "history", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame"]) {
  Object.defineProperty(globalThis, k, { value: (dom.window as never as Record<string, unknown>)[k], configurable: true, writable: true });
}
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

type Mod = { act: (f: () => void) => void; mount: (i: unknown, r: Map<string, Map<string, number>>) => () => void };
let m: Mod;
const channels: MessageChannel[] = [];
before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-instance-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    mode: "development",
    define: { "process.env.NODE_ENV": '"development"' },
    esbuild: { jsx: "automatic" },
    build: { ssr: join(root, "scripts/instance-page.harness.tsx"), outDir: out, emptyOutDir: true, rollupOptions: { output: { entryFileNames: "h.mjs", format: "es" } } },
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
});

test("the page: roles, access, the allow list with credentials, channels, the commit link", () => {
  const info = made("alpha");
  const un = m.mount(info, new Map([["worker", new Map([["api.anthropic.com", 12], ["evil.example", 2]])]]));
  const text = document.body.textContent ?? "";
  for (const t of ["alpha", "worker", "lead", "alpha-worker", "pull-request", "messages", "example/alpha-app", "registry.npmjs.org", ":443", "github-git", "claude", "Channels", "ready-for-review", "propose-ticket", "Max agents", "send-review on review.submitted"]) assert.ok(text.includes(t), t);
  assert.ok(/example\/alpha-app\s*write/.test(text) && /example\/alpha-app\s*read/.test(text), "write for the worker, read for the lead");
  assert.ok(text.includes("running 0123456"), text);
  assert.ok(text.includes("refused 12 in 24h"), "a refusal beside its name");
  assert.ok(text.includes("also refused: evil.example (2)"), "and one not on the list");
  assert.ok(text.includes("no x-headline"), "a warning");
  const hrefs = [...document.querySelectorAll("a")].map((a) => a.getAttribute("href"));
  assert.ok(hrefs.includes(`https://github.com/example/alpha-instance/tree/${info.commit.full}`), hrefs.join());
  assert.ok(hrefs.includes(`https://github.com/example/alpha-instance/blob/${info.commit.full}/instance.toml`));
  assert.ok(hrefs.includes(`https://github.com/example/alpha-instance/blob/${info.commit.full}/roles/worker.md`));
  assert.ok(hrefs.includes("https://github.com/example/alpha-work"));
  // Read-only: nothing to edit.
  assert.equal(document.querySelectorAll("input, textarea, select, button").length, 0);
  un();
});

test("instructions are collapsed, and text: a <script> in them is shown, never run", () => {
  const un = m.mount(made("alpha"), new Map());
  const details = [...document.querySelectorAll<HTMLDetailsElement>("details:not([data-type])")];
  assert.equal(details.length, 2);
  assert.ok(details.every((d) => !d.open), "collapsed");
  assert.equal(document.querySelectorAll("script").length, 0);
  const pre = details[0].querySelector("pre")!;
  assert.ok(pre.textContent!.includes("<script>window.pwned = 1</script>"));
  assert.equal(pre.children.length, 0);
  assert.equal((globalThis as Record<string, unknown>).pwned, undefined);
  un();
});

test("the channels mark each type as the platform's or the instance's, and a schema opens as text", () => {
  const un = m.mount(made("alpha"), new Map());
  const of = (t: string) => document.querySelector(`details[data-type="${t}"]`)!;
  assert.equal(of("task").getAttribute("data-origin"), "platform");
  assert.equal(of("ready-for-review").getAttribute("data-origin"), "platform");
  assert.equal(of("deploy-window").getAttribute("data-origin"), "instance");
  assert.ok(!(of("task") as HTMLDetailsElement).open, "collapsed");
  const pre = of("deploy-window").querySelector("pre")!;
  assert.ok(pre.textContent!.includes('"title": "deploy-window"'));
  assert.equal(pre.children.length, 0, "text, not markup");
  assert.equal(of("task").querySelector("pre")!.textContent!.includes('"title": "task"'), true);
  // The line lists only the instance's own types.
  assert.ok(document.body.textContent!.includes("The instance's own types: deploy-window"));
  
  un();
});

test("no link to a commit for a repo that isn't GitHub's, or a hash that isn't one", () => {
  const full = "0123456789abcdef0123456789abcdef01234567";
  assert.equal(commitUrl("https://github.com/o/r.git", full), `https://github.com/o/r/tree/${full}`);
  assert.equal(commitUrl("https://gitlab.com/o/r", full), undefined);
  assert.equal(commitUrl("https://github.com.evil.test/o/r", full), undefined);
  assert.equal(commitUrl("https://github.com/o/r", "main; x"), undefined);
  assert.equal(fileUrl("https://github.com/o/r", full, "../x"), undefined);
  assert.equal(fileUrl("https://github.com/o/r", full, "roles/a.md"), `https://github.com/o/r/blob/${full}/roles/a.md`);
  const un = m.mount({ ...made("beta"), repo: "https://gitlab.com/o/r" }, new Map());
  assert.equal([...document.querySelectorAll("a")].filter((a) => a.getAttribute("href")?.includes("/tree/")).length, 0);
  assert.ok(document.body.textContent!.includes("0123456"));
  un();
});

test("refusals go to a role only when every VM that reached the endpoint is its own", () => {
  const roles = vmRoles([{ agents: [{ vm: "w1", role: "worker" }, { vm: "l1", role: "lead" }] }]);
  const counted = {
    endpoints: [
      { key: "a.example", refused: [1, 2], agents: ["w1"] },
      { key: "shared.example", refused: [4], agents: ["w1", "l1"] },
      { key: "gone.example", refused: [5], agents: ["old"] },
      { key: "quiet.example", refused: [0], agents: ["w1"] },
    ],
  };
  const by = refusalsByRole(counted, roles);
  assert.deepEqual([...by.get("worker")!], [["a.example", 3]]);
  assert.equal(by.has("lead"), false);
  const r = refusalsFor(made("a").roles.worker.allow, new Map([["github.com", 1], ["z.example", 1], ["y.example", 3]]));
  assert.deepEqual([...r.by], [["github.com", 1]]);
  assert.deepEqual(r.also, [["y.example", 3], ["z.example", 1]]);
  assert.equal(span(600), "10m");
  assert.equal(span(7200), "2h");
});

test("the Schedules section lists each schedule, and is left out when there are none", () => {
  const without = m.mount(made("alpha"), new Map());
  assert.ok(!(document.body.textContent ?? "").includes("Schedules"));
  without();
  const un = m.mount({ ...made("alpha"), schedules: SCHEDULES }, new Map());
  const text = document.body.textContent ?? "";
  for (const t of ["Schedules", "quality-check", "weekdays at 07:00 UTC", "*/90 3 1,15 * * (Europe/Berlin)", "queued", "draft", "lead", "no one", "07:00 UTC", "not yet"]) assert.ok(text.includes(t), t);
  const a = document.querySelector('#schedule-quality-check a[href$="/messages/quality-check-20261201"]');
  assert.ok(a, "the last run links to its ticket");
  un();
});

test("a cron in words where it is simple, else as written with the zone", () => {
  assert.equal(cronWords("30 6 * * *", "UTC"), "every day at 06:30 UTC");
  assert.equal(cronWords("0 7 * * 1-5", "Europe/Berlin"), "weekdays at 07:00 Europe/Berlin");
  assert.equal(cronWords("0 9 * * 1", "UTC"), "Mondays at 09:00 UTC");
  assert.equal(cronWords("0 9 * * 0", "UTC"), "Sundays at 09:00 UTC");
  assert.equal(cronWords("0 9 * * 7", "UTC"), "Sundays at 09:00 UTC");
  assert.equal(cronWords("0 9 * * 6,0", "UTC"), "weekends at 09:00 UTC");
  assert.equal(cronWords("0 9 15 * *", "UTC"), "day 15 of each month at 09:00 UTC");
  assert.equal(cronWords("*/15 * * * *", "UTC"), "*/15 * * * * (UTC)");
  assert.equal(cronWords("0 9 1 6 *", "UTC"), "0 9 1 6 * (UTC)");
  assert.equal(cronWords("0 9 1 * 1", "UTC"), "0 9 1 * 1 (UTC)");
});
