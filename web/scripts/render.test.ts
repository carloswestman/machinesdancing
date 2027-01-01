import test, { before } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { readFileSync, readdirSync } from "node:fs";
import { build } from "vite";
import { colors } from "../src/style/tokens.ts";

type R = (which: "tickets" | "down" | "chat" | "answerable" | "stop" | "actions" | "waiting" | "now" | "charts" | "finished" | "timeline" | "markdown" | "review" | "agents" | "ticketspage" | "slots" | "agentrow" | "picker" | "rail" | "ticketpage" | "convfacts", data?: unknown) => string;
let render: R;

before(async () => {
  const out = mkdtempSync(join(tmpdir(), "web-render-"));
  const root = new URL("..", import.meta.url).pathname;
  await build({
    root,
    logLevel: "silent",
    configFile: false,
    esbuild: { jsx: "automatic" },
    build: {
      ssr: join(root, "src/render.tsx"),
      outDir: out,
      emptyOutDir: true,
      rollupOptions: { output: { entryFileNames: "render.mjs", format: "es" } },
    },
    ssr: { noExternal: true },
  });
  render = (await import(join(out, "render.mjs"))).render;
});

const hostile = '<img src=x onerror=alert(1)><script>alert(1)</script>';

test("tickets show state, agent, turns, tokens and pull request; a question waiting leads", () => {
  const html = render("tickets", {
    tickets: [
      { ticket: "quiet", state: "queued", title: "later" },
      {
        ticket: "asks",
        state: "in-flight",
        title: hostile,
        pull_request: "https://github.com/o/r/pull/3",
        agents: [{ role: "worker", vm: "vm1", status: "active", turns: 3, tokens: 1234, in_turn: false, budget: { turns: 10, tokens: 5000 }, waiting_for_answer: "Q1" }],
      },
      { ticket: "pr-js", state: "review", pull_request: "javascript:alert(1)" },
    ],
    slots: { max: 2, used: 1 },
  });
  assert.ok(html.indexOf("quiet") < html.indexOf("asks"), "the queue is above what runs");
  for (const s of ["question waiting", "turns", "1,234", "5,000", 'href="https://github.com/o/r/pull/3"']) assert.ok(html.includes(s), s);
  assert.ok(!html.includes('href="javascript:'));
  assert.ok(!html.includes("<img") && !html.includes("<script"), "agent text is escaped");
});

test("a tool that is down is shown as down", () => {
  assert.match(render("down"), /regisseur is down/);
});

test("a conversation shows refs, open questions and refusals, as text", () => {
  const html = render("chat", [
    { id: "1", at: "2026-11-28T10:00:00Z", from: "vm1", to: "human", type: "question", refs: ["https://github.com/o/r/pull/3", "javascript:x"], body: { text: hostile } },
    { id: "2", from: "vm1", to: "system", type: "finding", outcome: "rejected", reason: "no source", body: { text: "x" } },
  ]);
  assert.match(html, /waiting for an answer/);
  assert.match(html, /refused: no source/);
  assert.ok(html.includes('href="https://github.com/o/r/pull/3"'));
  assert.ok(!html.includes('href="javascript:'));
  assert.ok(!html.includes("<img"));
});

test("only an open question has an answer box, and only where answering is possible", () => {
  const log = [
    { id: "1", from: "vm1", to: "human", type: "question", body: { text: hostile } },
    { id: "2", from: "human", to: "vm1", type: "answer", body: { text: "yes" } },
    { id: "3", from: "vm1", to: "human", type: "question", body: { text: "again?" } },
  ];
  const html = render("answerable", log);
  assert.equal(html.split("<textarea").length - 1, 1, "one box, under the open question");
  assert.ok(html.indexOf("again?") < html.indexOf("<textarea"));
  assert.ok(!html.includes("<img"));
  assert.ok(!render("chat", log).includes("<textarea"), "no box when the view can't answer");
});

test("the stop button's confirmation is built into the page and says what stopping does", () => {
  const html = render("stop", "t1");
  assert.match(html, /Stop this ticket/);
  assert.ok(!html.includes("alertdialog"), "asks only after the click");
});

test("a conversation's side pane has Stop, and none of a draft's actions", () => {
  const queued = render("actions", { ticket: "q1", state: "in-flight", agents: [] });
  assert.match(queued, /Stop this ticket/);
  for (const w of ["Queue", "Edit", "Discard"]) assert.ok(!queued.includes(`>${w}<`));
});

test("the questions waiting say how long, and open their ticket", () => {
  const html = render("waiting", [{ ticket: "t1", title: hostile, agent: "worker vm1", question: "Q", kind: "question", waited: 5 * 60_000 }]);
  assert.match(html, /waiting 5m/);
  assert.ok(html.includes('href="/messages/t1"'));
  assert.ok(!html.includes("<img"));
  assert.match(render("waiting", []), /Nothing is waiting for you\./);
});

test("a review waiting links to its pull request", () => {
  const html = render("waiting", [
    { ticket: "t1", agent: "worker vm1", question: "Q", kind: "question", waited: 60_000 },
    { ticket: "t2", agent: "worker vm2", question: "R", kind: "review", pull_request: "https://github.com/o/r/pull/132", waited: 12 * 60_000 },
  ]);
  assert.ok(html.indexOf("t1") < html.indexOf("t2"));
  assert.ok(html.includes('href="https://github.com/o/r/pull/132"'));
  assert.match(html, /PR #132(<!-- -->)? to review/);
});

const sec = { needs: [], available: true, unavailable: [] as string[] };
const metrics = (o: object = {}) => ({
  range: "7d",
  days: ["2026-11-26", "2026-11-27"],
  from: "",
  now: "",
  sources: { regisseur: { loaded: true, available: true, error: null }, mime: { loaded: true, available: true, error: null } },
  post84_since: null,
  range_has_pre84_events: true,
  interrupted_turns: 0,
  throughput: { ...sec, per_day: [{ day: "2026-11-27", done: 2 }], total: 2 },
  cycle: { ...sec, tickets: [{ ticket: "t1", done_at: "", start_basis: "seen", cycle_s: 7200, agent_s: 3600, human_s: 1800, other_s: 1800 }], median_cycle_s: 7200, with_cycle: 1, without_start: 0, start_in_flight: 0 },
  usage: { ...sec, per_day: [{ day: "2026-11-27", turns: 3, tokens: 900, agent_seconds: 60, tokens_in: 1, tokens_out: 1, tokens_cache_write: 1, tokens_cache_read: 1, budget_turns: 30, budget_tokens: 1000, agents_without_budget: 0 }], per_ticket: [{ ticket: "t1", turns: 3, tokens: 900, turns_total: 3, tokens_total: 900, budget_turns: 30, budget_tokens: 1000, state: "done" }], totals: { turns: 3, tokens: 900, tokens_in: 1, tokens_out: 1, tokens_cache_write: 1, tokens_cache_read: 1 }, gaps: { turns_without_split: 2, turns_without_tokens: 0, agent_days_without_budget: 0 } },
  blocked: { ...sec, by_kind: { "budget-tokens": 1, unknown: 1 }, per_day: [{ day: "2026-11-27", blocks: 2 }] },
  problems: { ...sec, list: [{ kind: "block", reason: "budget-tokens: budget", ticket: "t1", day: "2026-11-27" }, { kind: "mime-refused", reason: "no such recipient", ticket: null, day: "2026-11-27" }] },
  failed_ready: { ...sec, per_day: [{ day: "2026-11-27", check: 1, nudge: 2, accepted: 1 }], check_before_kind: 0 },
  refusals: { mime: { ...sec, per_day: [{ day: "2026-11-27", refused: 1 }], by_reason: [{ reason: hostile, count: 1 }], total: 1 }, barre: { available: true, total: 4, per_day: [{ day: "2026-11-27", refused: 4 }] } },
  ...o,
});

test("the dashboard has three tiles with sublines and four charts, each with a table", () => {
  const html = render("charts", metrics());
  for (const t of ["Tickets done", "Median cycle time", "Tokens", "waiting for you", "per ticket", "Tickets done per day", "Where the time goes", "Tokens per day", "Problems per day"]) assert.ok(html.includes(t), t);
  assert.equal(html.split("Show as a table").length - 1, 4);
  assert.ok(html.includes("What these numbers can&#x27;t say") || html.includes("What these numbers can't say"));
  assert.ok(!html.includes("barre: since"), "barre has a record: no since");
  assert.ok(html.includes("no kind recorded"), "an unknown block kind is named as such");
  // A reason written by a sender is text.
  assert.ok(!html.includes("<img src=x"));
  assert.ok(!html.includes("<script>alert"));
});

test("the removed charts and tiles are gone", () => {
  const html = render("charts", metrics());
  for (const t of ["Turns per day", "Turns per ticket", "Tokens per ticket", "Why tickets blocked", "Failed ready-for-review</h3", "Messages refused by mime", "Throughput", "Cycle time per ticket"]) assert.ok(!html.includes(t), t);
  assert.ok(!html.includes(">Turns<"));
});

test("Problems says so in one line when there are none", () => {
  const none = { ...sec, per_day: [] };
  const html = render("charts", metrics({ blocked: { ...sec, by_kind: {} }, failed_ready: { ...sec, per_day: [{ day: "2026-11-27", check: 0, nudge: 0, accepted: 1 }] }, refusals: { mime: { ...none, by_reason: [], total: 0 }, barre: { available: true, per_day: [] } } }));
  assert.ok(html.includes("No problems in this range."));
  const full = render("charts", metrics());
  assert.ok(!full.includes("No problems in this range."));
});

test("Close to its budget appears only at 50% or more", () => {
  const usage = (tokens: number, turns = 3) => ({ ...metrics().usage, per_ticket: [{ ticket: "t1", turns, tokens, turns_total: turns, tokens_total: tokens, budget_turns: 30, budget_tokens: 1000, state: "done" }] });
  assert.ok(!render("charts", metrics({ usage: usage(490) } as object)).includes("Close to its budget"));
  const html = render("charts", metrics({ usage: usage(500) } as object));
  assert.ok(html.includes("Close to its budget") && html.includes("50%") && html.includes("tokens budget"));
  assert.ok(render("charts", metrics({ usage: usage(100, 15) } as object)).includes("turns budget"));
});

test("a tool that can't be read is named, and the sections that don't need it are still there", () => {
  const down = { needs: ["mime"], available: false, unavailable: ["mime"] };
  const html = render("charts", metrics({ cycle: down, refusals: { mime: down, barre: { available: false, error: "no socket" } } }));
  assert.ok(html.includes("not available"));
  assert.ok(html.includes("mime"));
  assert.ok(html.includes("Tickets done per day"));
  assert.ok(!html.includes("Where the time goes"));
});

test("the live part says agents, queue, review and blocked with reasons", () => {
  const html = render("now", {
    slots: { max: 3, used: 1 },
    queue: ["next"],
    tickets: [
      { ticket: "rev", state: "review" },
      { ticket: "stuck", state: "blocked", reason: "budget: tokens" },
    ],
  });
  for (const w of ["Agents", "Queue", "In review", "waiting for you", "Blocked", "next", "rev", "stuck", "budget: tokens", "blocked"]) assert.ok(html.includes(w), w);
  assert.ok(html.includes('href="/"') && html.includes('href="/tickets"'), "each card is a link");
});

test("every finished row has the same lines, says 1 turn, and shows a pull request as #n", () => {
  const mk = (ticket: string, extra: object) => ({ ticket, state: "done", finished: "2026-11-29T19:56:20Z", ...extra });
  const html = render("finished", [
    mk("a", { title: "T", pull_request: "https://github.com/o/r/pull/85", turns: 1, tokens: 1234 }),
    mk("r1-done", { pull_request: "https://github.com/o/r/pull/9" }),
    ...[1, 2, 3, 4, 5].map((n) => mk(`t${n}`, { turns: 3, tokens: 5 })),
  ]);
  assert.match(html, />#85</);
  assert.match(html, /1 turn</);
  assert.doesNotMatch(html, /1 turns/);
  assert.doesNotMatch(html, />https:\/\/github/);
  assert.match(html, /2026-11-29 19:56 UTC/);
  assert.match(html, /Show the other 2/);
  assert.equal((html.match(/<li/g) ?? []).length, 5);
});

test("the timeline tells moments by one rule: min ago, clock, day and time; a day header only for an earlier day", () => {
  // A fixed now, 12:00 UTC, so the rows' days never depend on when the test runs.
  const now = Date.UTC(2026, 11, 20, 12, 0);
  const html = render("timeline", {
    now,
    events: [
      { id: "a", at: new Date(now - 2 * 86_400_000).toISOString(), event: "error", error: "old" },
      { id: "b", at: new Date(now - 3 * 3_600_000).toISOString(), event: "error", error: "hours" },
      { id: "c", at: new Date(now - 5 * 60_000).toISOString(), event: "error", error: "recent" },
    ],
  });
  assert.match(html, /5 min ago/);
  assert.equal((html.match(/ UTC<\/p>/g) ?? []).length, 1, "one day header, for the earlier day");
  assert.match(html, /\d{4}-\d\d-\d\d(<!-- -->)? UTC<\/p>/);
  assert.doesNotMatch(html, /\d\d:\d\d:\d\d</, "no seconds in a row");
});

test("the timeline is newest first, and a day header shows where the day changes from the row above", () => {
  const now = Date.UTC(2026, 11, 20, 12, 0);
  const html = render("timeline", {
    now,
    events: [
      { id: "a", at: "2026-12-17T10:00:00Z", event: "error", error: "first-old" },
      { id: "b", at: "2026-12-17T11:00:00Z", event: "error", error: "second-old" },
      { id: "c", at: "2026-12-18T09:00:00Z", event: "error", error: "third-mid" },
      { id: "d", at: "2026-12-20T11:00:00Z", event: "error", error: "fourth-today" },
    ],
  });
  const at = (w: string) => html.indexOf(w);
  assert.ok(at("fourth-today") < at("third-mid") && at("third-mid") < at("second-old") && at("second-old") < at("first-old"), "newest at the top");
  const days = [...html.matchAll(/(\d{4}-\d\d-\d\d)(?:<!-- -->)? UTC<\/p>/g)].map((m) => m[1]);
  assert.deepEqual(days, ["2026-12-18", "2026-12-17"], "today has no header; each earlier day shows once, where it begins in this order");
  assert.match(html, /<h3[^>]*>Timeline<\/h3>/, "the heading is inside the panel");
});

test("the timeline words blocks, failed checks and errors, links only https, and can't be widened", () => {
  const long = "x".repeat(300);
  const html = render("timeline", {
    now: Date.UTC(2026, 11, 1, 12),
    pullRequest: "https://github.com/o/r/pull/3",
    events: [
      { id: "1", at: "2026-11-29T19:56:20Z", event: "ticket.state", from: "ready", to: "in-flight" },
      { id: "2", at: "2026-11-29T19:57:00Z", event: "ticket.state", from: "in-flight", to: "blocked", by: "regisseur", why: hostile },
      { id: "3", at: "2026-11-30T00:01:00Z", event: "not-ready", kind: "check", reason: long },
      { id: "4", at: "2026-11-30T00:02:00Z", event: "error", error: "GitHub 502" },
      { id: "5", at: "2026-11-30T00:03:00Z", event: "review", review: "javascript:alert(1)" },
    ],
  });
  assert.match(html, /blocked/);
  assert.match(html, /told: check failed/);
  assert.match(html, /error/);
  assert.match(html, /Nov 29, 19:56/);
  assert.match(html, /2026-11-30(<!-- -->)? UTC/, "a new day is said");
  assert.match(html, /href="https:\/\/github.com\/o\/r\/pull\/3"/);
  assert.doesNotMatch(html, /javascript:/);
  assert.doesNotMatch(html, /<img|<script/);
  assert.match(html, /overflow-wrap:anywhere/);
  assert.match(render("timeline", { events: [] }), /No events yet/);
  assert.match(render("timeline", { events: [], finished: true }), /finished before the 30 days/);
  assert.match(html, />#3</, "the pull request is #n, as in the list");
  assert.doesNotMatch(html, />https:\/\/github.com\/o\/r\/pull\/3</);
});

test("a long URL in a message body or its refs wraps anywhere", () => {
  const url = "https://example.com/" + "a".repeat(300);
  const html = render("chat", [{ id: "1", from: "worker:v", to: "system", type: "progress", body: { text: url }, refs: [url] }]);
  assert.match(html, /whitespace-pre-wrap text-sm \[overflow-wrap:anywhere\]/);
  assert.match(html, /min-w-0 \[overflow-wrap:anywhere\]/);
});

test("rendered Markdown has real headings h2 to h4 and the reading styles", () => {
  const html = render("markdown", "# One\n\n## Two\n\n### Three\n\n#### Four\n\ntext with `code` and **bold**\n\n- a\n  - b");
  assert.match(html, /^<div class="prose prose-invert [^"]*">/);
  assert.match(html, /<h2>One<\/h2><h2>Two<\/h2><h3>Three<\/h3><h4>Four<\/h4>/);
  assert.doesNotMatch(html, /text-sm|font-semibold/);
  assert.match(html, /<ul><li>a<ul><li>b<\/li><\/ul><\/li><\/ul>/);
});

test("the reading styles are set from the tokens, not the plugin's grays", async () => {
  const { default: config } = await import("../tailwind.config.ts");
  const css = (config.theme.extend.typography.DEFAULT as { css: Record<string, unknown> }).css;
  assert.equal(css["--tw-prose-body"], colors.body);
  assert.equal(css["--tw-prose-invert-body"], colors.body);
  assert.equal(css["--tw-prose-bold"], colors.fg);
  assert.equal(css["--tw-prose-invert-quote-borders"], colors.line);
  assert.equal(css["--tw-prose-invert-bullets"], colors.muted);
  assert.equal(css.fontSize, "1rem");
  assert.equal(css.lineHeight, "1.65");
  assert.notEqual(colors.body, colors.fg);
});

test("a ticket in review shows the lead's proposed review: chip, text, commit and the button", () => {
  const ticket = { ticket: "t1", state: "review", pull_request: "https://github.com/o/r/pull/3" };
  const messages = [
    { id: "01", at: "2026-12-04T10:00:00Z", from: "lead:v1", to: "human", type: "propose-review", refs: ["https://github.com/o/work/blob/HEAD/tickets/t1.md"], body: { pull_request: "https://github.com/o/r/pull/3", verdict: "changes", text: "Reviewed commit abc1234.\n\n- `cargo test` **passed**\n\n" + hostile } },
  ];
  const html = render("review", { ticket, messages });
  assert.match(html, /changes requested/);
  assert.match(html, /<strong>passed<\/strong>/);
  assert.match(html, /for commit <span class="font-mono">abc1234<\/span>/);
  assert.match(html, /Copy and open the pull request/);
  assert.ok(!html.includes("<script"), html);
  assert.ok(!html.includes("<img"), html);
  // Not in review: nothing.
  assert.equal(render("review", { ticket: { ...ticket, state: "in-flight" }, messages }), "");
});

test("a conversation hides the ref to its own ticket and keeps the others", () => {
  const own = "https://github.com/o/w/blob/HEAD/tickets/lead-1.md";
  const pr = "https://github.com/o/r/pull/9";
  const messages = [{ id: "1", from: "lead:v", to: "human", type: "progress", body: { text: "x" }, refs: [own, pr] }];
  const html = render("chat", { messages, ticket: "lead-1" });
  assert.ok(!html.includes(own));
  assert.ok(html.includes(pr));
  assert.ok(render("chat", { messages, ticket: "other" }).includes(own));
  assert.ok(render("chat", messages).includes(own));
});

test("ready-for-review shows its summary first, then its pull request and commit as fields", () => {
  const body = { pull_request: "https://github.com/o/r/pull/128", head: "0123456789abcdef0123456789abcdef01234567", summary: "Did <b>it</b>" };
  const html = chat([{ id: "1", from: "worker:v", to: "system", type: "ready-for-review", body }]);
  assert.match(html, /<a [^>]*href="https:\/\/github.com\/o\/r\/pull\/128"[^>]*>#128<\/a>/);
  assert.match(html, /head<\/dt><dd[^>]*><span class="font-mono">0123456</);
  assert.ok(!html.includes("0123456789"));
  assert.ok(html.indexOf("Did &lt;b&gt;it&lt;/b&gt;") < html.indexOf("pull request"), "the headline comes first");
  assert.ok(!html.includes("&quot;head&quot;"));
});

test("a task shows its title as the headline and its text in full, without the ticket and workspace", () => {
  const text = Array.from({ length: 30 }, (_, i) => `ticket line ${i}`).join("\n");
  const body = { ticket: "messages-read", title: "Every message reads well", text, workspace: "/home/agent/w", repo: "o/r", branch: "ticket/x" };
  const html = chat([{ id: "1", from: "system", to: "worker:v", type: "task", body }]);
  assert.ok(html.indexOf("Every message reads well") < html.indexOf("ticket line 0"));
  assert.doesNotMatch(html, /line-clamp-6|show more/);
  assert.match(html, /ticket line 29/);
  assert.doesNotMatch(html, /\/home\/agent\/w|>workspace<|>ticket</);
  assert.match(html, />branch</);
});

test("a conflict shows its files joined and its pull request", () => {
  const body = { pull_request: "https://github.com/o/r/pull/9", files: ["a.rs", "b.rs"] };
  const html = chat([{ id: "1", from: "system", to: "worker:v", type: "conflict", body }]);
  assert.match(html, /<li>a\.rs<\/li><li>b\.rs<\/li>/);
  assert.match(html, />#9<\/a>/);
});

test("an instance type with an x-headline renders with no code for it", () => {
  const made = { "x-headline": "what", properties: { what: {}, where: {}, tags: {} } };
  const html = render("chat", { messages: [{ id: "1", from: "a", to: "b", type: "sighting", body: { where: "https://example.com/z", what: "A heron", tags: ["x", "y"] } }], types: { sighting: made } });
  assert.ok(html.indexOf("A heron") < html.indexOf("example.com/z"));
  assert.match(html, /href="https:\/\/example.com\/z"/);
  assert.match(html, /<li>x<\/li><li>y<\/li>/);
});

test("a type with no schema falls back to its text, or JSON", () => {
  const html = chat([
    { id: "1", from: "a", to: "b", type: "gone", body: { text: "plain words" } },
    { id: "2", from: "a", to: "b", type: "gone", body: { k: 1 } },
  ]);
  assert.match(html, /plain words/);
  assert.match(html, /&quot;k&quot;: 1/);
});


test("a ticket with no agent shows no Agents section, and a ticket page has no Events tab", async () => {
  assert.equal(render("agents", { ticket: "t", state: "queued" }), "");
  assert.doesNotMatch(render("agents", { ticket: "t", state: "review", agents: [] }), /No agent|Agents/);
  const html = render("agents", { ticket: "t", state: "in-flight", agents: [{ role: "worker", vm: "vm1", status: "active", turns: 1, tokens: 5, in_turn: false }] });
  assert.match(html, /Agents/);
  assert.doesNotMatch(html, /role="tab"|Events/);
  const { readFile } = await import("node:fs/promises");
  const src = await readFile(new URL("../src/components/TicketFacts.tsx", import.meta.url), "utf8");
  assert.doesNotMatch(src, /Tabs\.|value="events"|\n\s*Events\n|No agent is running for it/);
});

test("the Tickets page is the tickets: no feed, no Live or Activity section", () => {
  const html = render("ticketspage", { tickets: [{ ticket: "open", state: "queued", title: "later" }, { ticket: "done", state: "merged" }] });
  assert.match(html, /open/);
  assert.doesNotMatch(html, /Activity|id="live-h"|>Live</);
});

test("the timeline has one entry for a turn, no \"ticket seen\", and \"written\" for the first state", () => {
  const html = render("timeline", {
    events: [
      { id: "1", at: "2026-11-29T10:00:00Z", event: "ticket.seen", ticket: "t" },
      { id: "2", at: "2026-11-29T10:00:01Z", event: "ticket.state", to: "draft", by: "human", via: "viewer", why: "written by the human, from the web app" },
      { id: "3", at: "2026-11-29T10:01:00Z", event: "turn.started", turn: 1, vm: "v", for: ["task"] },
      { id: "4", at: "2026-11-29T10:05:01Z", event: "turn.ended", turn: 1, vm: "v", seconds: 241, tokens: 86700, tokens_in: 100, tokens_out: 200 },
    ],
  });
  assert.doesNotMatch(html, /ticket seen|started|ended|\? →/);
  assert.match(html, /written/);
  assert.match(html, /by you, from the web app/);
  assert.match(html, /turn 1 · the task · 4m 1s · 86\.7k tokens/);
  assert.equal((html.match(/turn 1/g) ?? []).length, 1);
});

test("a review message to the worker shows its fields, not JSON", () => {
  const html = chat([{ id: "1", at: "2026-12-12T10:00:00Z", from: "system", to: "worker:v", type: "review", body: { by: "reviewer", pull_request: "https://github.com/o/r/pull/130", review: "https://github.com/o/r/pull/130#pullrequestreview-9", state: "changes_requested" } }]);
  assert.match(html, /href="https:\/\/github.com\/o\/r\/pull\/130#pullrequestreview-9"[^>]*>#130</);
  assert.match(html, /reviewer/);
  assert.match(html, /changes requested/);
  assert.doesNotMatch(html, /changes_requested|&quot;by&quot;/);
});

/** regisseur's own schemas, as GET /api/types serves them. */
const typesDir = join(import.meta.dirname, "../../crates/regisseur/types");
const types = Object.fromEntries(readdirSync(typesDir).map((f) => [f.replace(/\.json$/, ""), JSON.parse(readFileSync(join(typesDir, f), "utf8"))]));
const chat = (messages: unknown[], extra: Record<string, unknown> = {}) => render("chat", { messages, types, ...extra });

const flat = (html: string) => html.replace(/<!-- -->/g, "");
const parkedWorker = { role: "worker", vm: "vm1", status: "parked", parked_since: "2026-12-17T17:42:10Z", parked_reason: "review", turns: 1, tokens: 5, in_turn: false };

test("a parked agent: the Agents section says since when and why, in the system's words", () => {
  const html = flat(render("agents", { ticket: "t", state: "in-flight", agents: [parkedWorker, { role: "worker", vm: "vm2", status: "active", turns: 1, tokens: 5, in_turn: true }], now: Date.UTC(2026, 11, 18, 12) }));
  assert.match(html, /parked since .*Dec 17, 17:42.* · review/);
  assert.match(html, /in a turn/);
});

test("a parked agent's row in the graph list says parked, and since when", () => {
  const html = flat(render("agentrow", { ticket: "t", vm: "vm1", id: "a:vm1", state: "waiting", parked: { since: "12m", reason: "in-flight" }, checked: false, edges: [] }));
  assert.match(html, /parked 12m · in-flight/);
});

test("a parked agent that waits on the human says both: PR to review, parked", () => {
  const html = flat(render("agentrow", { ticket: "t", vm: "vm1", id: "a:vm1", state: "review", parked: { since: "12m", reason: "review" }, checked: false, edges: [] }));
  assert.match(html, /parked 12m/);
  assert.match(html, /review/);
});

test("the timeline has parked · review and woken", () => {
  const html = render("timeline", { events: [
    { id: "1", at: "2026-12-17T17:42:00Z", event: "agent.parked", vm: "vm1", reason: "review" },
    { id: "2", at: "2026-12-17T18:00:00Z", event: "agent.woken", vm: "vm1", was_parked_for: "review" },
  ] });
  assert.match(html, /parked · review/);
  assert.match(html, /woken/);
});

test("the slot pill counts parked agents apart, and only when there are some", () => {
  assert.match(render("slots", { tickets: [], slots: { max: 3, used: 1, parked: 1 } }).replace(/<!-- -->/g, ""), /slots 1 \/ 3\s*<span[^>]*>· 1 parked/);
  assert.doesNotMatch(render("slots", { tickets: [], slots: { max: 3, used: 1, parked: 0 } }), /parked/);
  assert.doesNotMatch(render("slots", { tickets: [], slots: { max: 3, used: 1 } }), /parked/);
});

test("the chip counts every host's slots, not the instance's own, and falls back without them", () => {
  const chip = (slots: object, queue: string[] = []) => render("slots", { tickets: [], slots, queue }).replace(/<!-- -->/g, "");
  const one = chip({ max: 2, used: 1, host: { max: 3, used: 2 } });
  assert.match(one, /slots 2 \/ 3/);
  assert.match(one, /every agent of every instance, on every host/);
  assert.match(chip({ max: 2, used: 1, hosts: [{ max: 3, used: 2 }, { max: 2, used: 1 }] }), /slots 3 \/ 5/);
  assert.match(chip({ max: 3, used: 1, parked: 1, host: { max: 3, used: 2 } }, ["q"]), /slots 2 \/ 3\s*<span[^>]*>· 1 parked.*· 1 queued/);
  assert.match(chip({ max: 2, used: 1 }), /slots 1 \/ 2/);
});

test("the Agents card has a Slots line and the instance's cap as its own", () => {
  const html = flat(render("now", { tickets: [], slots: { max: 2, used: 1, host: { max: 3, used: 2 } } }));
  assert.match(html, /Slots 2 of 3/);
  assert.match(html, /this instance may run 2/);
});

test("a queued ticket shows what holds it back", () => {
  const html = (waits?: string) => flat(render("tickets", { tickets: [{ ticket: "q-1", state: "queued", waits, agents: [] }], slots: { max: 2, used: 2 }, instance: "alpha" }));
  assert.match(html("slots"), /waiting for a slot/);
  assert.match(html("cap"), /waiting: alpha at its cap \(2\)/);
  assert.doesNotMatch(html(), /waiting/);
});

test("the dashboard's Agents card says N parked when N > 0", () => {
  const list = (agents: object[]) => ({ tickets: [{ ticket: "t", state: "in-flight", agents }], slots: { max: 3, used: 1, parked: 1 } });
  assert.match(flat(render("now", list([parkedWorker]))), /1 parked/);
  assert.doesNotMatch(render("now", list([{ ...parkedWorker, status: "active" }])), /1 parked/);
});

test("a refused message shows its reason without mime's schema, and a long headline is not bold", () => {
  const html = chat([
    { id: "1", from: "a", to: "system", type: "note", outcome: "refused", reason: `body doesn't match; expected: {"type":"object","SCHEMA":1}`, body: { text: "word ".repeat(40) } },
  ]);
  assert.match(html, /refused: body doesn&#x27;t match/);
  assert.doesNotMatch(html, /SCHEMA/);
  assert.doesNotMatch(html, /font-semibold">(<!-- -->)?word/);
});

test("the instance picker is shown for two instances or more, and adds nothing for one", () => {
  assert.equal(render("picker", { names: ["a"], current: "a" }), "");
  assert.equal(render("picker", { names: [], current: "" }), "");
  const html = render("picker", { names: ["alpha", "beta"], current: "beta" });
  assert.match(html, /aria-label="Instance"/);
  assert.match(html, /<option value="alpha">alpha<\/option>/);
  assert.match(html, /<option value="beta" selected="">beta<\/option>/);
  // No help text, no icon: the control and its names.
  assert.doesNotMatch(html, /title=|<svg|\?/);
});

test("the picker shows how many things wait for you in each other instance, and a mark when any does", () => {
  const html = render("picker", { names: ["alpha", "beta", "gamma"], current: "alpha", pending: { beta: 2, alpha: 5 } });
  assert.match(html, /<option value="beta">beta \(2\)<\/option>/);
  assert.match(html, /<option value="alpha" selected="">alpha<\/option>/);
  assert.match(html, /<option value="gamma">gamma<\/option>/);
  assert.match(html, /data-testid="picker-mark"/);
  // Nothing waits elsewhere (the current one's own don't count): no mark.
  assert.doesNotMatch(render("picker", { names: ["alpha", "beta"], current: "alpha", pending: { alpha: 5 } }), /picker-mark|\(5\)/);
  assert.doesNotMatch(render("picker", { names: ["alpha", "beta"], current: "alpha" }), /picker-mark/);
});

test("a rail row has the meaning's glyph and colour, and only a meaning that isn't quiet is bold", async () => {
  const MEANING = { blocked: { glyph: "■", text: "text-blocked" }, fault: { glyph: "!", text: "text-muted" }, told: { glyph: "›", text: "text-muted" }, question: { glyph: "?", text: "text-human" }, quiet: { glyph: "·", text: "text-muted" } };
  for (const kind of ["blocked", "fault", "told", "question", "quiet"] as const) {
    const html = render("rail", [{ kind, text: `a ${kind} thing`, detail: "why" }]);
    const m = MEANING[kind];
    assert.match(html, new RegExp(`data-meaning="${kind}"[^>]*class="[^"]*${m.text}[^"]*"|class="[^"]*${m.text}[^"]*"[^>]*data-meaning="${kind}"`), kind);
    assert.ok(html.includes(`>${kind === "quiet" ? "·" : m.glyph}</span>`), `${kind}: glyph`);
    assert.equal(html.includes("font-semibold"), kind !== "quiet", `${kind}: bold`);
    assert.ok(html.includes("why"), "detail");
  }
});

const scheduled = { ticket: "quality-check-20261201", title: "Quality check", state: "in-flight", origin: "schedule:quality-check", role: "worker" };

test("a ticket a schedule made says \"made by schedule\", linking to the schedule's page, on the board, the ticket page and the conversation", () => {
  const board = render("tickets", { tickets: [scheduled, { ticket: "d1", state: "draft", origin: "schedule:sweep" }, { ticket: "d2", state: "draft", origin: "worker:ab12cd34" }] });
  assert.match(board, /made by schedule(?:<!-- -->)?\s*<a[^>]*href="[^"]*\/tickets\/schedules\/quality-check"[^>]*>quality-check<\/a>/);
  assert.match(board, /made by schedule(?:<!-- -->)?\s*<a[^>]*\/tickets\/schedules\/sweep"/, "a draft too");
  assert.ok(!board.includes("proposed by <span class=\"font-mono\">schedule:"), "not the raw origin");
  assert.ok(board.includes("proposed by"), "an agent's proposal still says so");
  const page = render("ticketpage", { ...scheduled, state: "queued", text: "Check." });
  assert.match(page, /made by schedule(?:<!-- -->)?\s*<a[^>]*\/tickets\/schedules\/quality-check"/);
  assert.ok(!page.includes("proposed by"));
  const conv = render("convfacts", scheduled);
  assert.match(conv, /made by schedule(?:<!-- -->)?\s*<a[^>]*\/tickets\/schedules\/quality-check"/);
  assert.ok(!render("convfacts", { ticket: "t", state: "in-flight", origin: "worker:ab" }).includes("made by"));
});

test("nothing-to-do reads in the conversation with its text, and its reason shows on the finished list", () => {
  const messages = [{ id: "n1", at: "2026-12-01T07:20:00Z", from: "worker:v", to: "system", type: "nothing-to-do", body: { text: "all 40 samples match", refs: ["a/b"] } }];
  const html = render("chat", { messages, ticket: "t1", types: { "nothing-to-do": { "x-headline": "text", properties: {} } } });
  assert.ok(html.includes("nothing to do") && html.includes("all 40 samples match"), html);
  assert.ok(!html.includes("&quot;text&quot;"));
  const done = render("finished", [{ ticket: "q", state: "done", origin: "schedule:quality-check", finished: "2026-12-01T07:21:00Z", reason: "nothing to do: all 40 samples match" }]);
  assert.ok(done.includes("nothing to do: all 40 samples match"));
  assert.match(done, /made by schedule(?:<!-- -->)?\s*<a[^>]*\/tickets\/schedules\/quality-check"/, "and which schedule made it");
  const tl = render("timeline", { events: [{ event: "schedule.ran", schedule: "quality-check", time: "2026-12-01T07:00:00Z", ticket: "q", at: "2026-12-01T07:00:01Z" }, { event: "nothing-to-do", ticket: "q", text: "all 40 samples match", at: "2026-12-01T07:20:00Z" }], now: Date.parse("2026-12-01T08:00:00Z") });
  assert.ok(tl.includes("made by schedule quality-check for 2026-12-01 07:00 UTC"), tl);
  assert.ok(tl.includes("nothing to do: all 40 samples match"));
});
