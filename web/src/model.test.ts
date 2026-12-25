import test from "node:test";
import assert from "node:assert/strict";
import { timelineRow, formatSeconds, turnTokens, formatWait, ulidTime, waiting, attention, bodyText, feedItem as feedItemOrNone, addFeed, timelineRows, barreTarget, endpoints, mergeMessages, visibleRefs, health, openQuestions, related, safeUrl, sortTickets, splitTickets, type Message, type Ticket, taskUrl, slotCount, waitReason, waitingForYou, pickerCounts } from "./model.ts";

const feedItem = (...a: Parameters<typeof feedItemOrNone>) => feedItemOrNone(...a)!;
const agent = (o: object = {}) => ({ role: "worker", vm: "vmA", status: "active", turns: 1, tokens: 10, in_turn: false, ...o });

test("a question waiting outranks blocked, which outranks active, which outranks the rest", () => {
  const ts: Ticket[] = [
    { ticket: "d", state: "queued" },
    { ticket: "c", state: "in-flight", agents: [agent({ in_turn: true })] },
    { ticket: "b", state: "blocked", agents: [agent({ status: { blocked: { reason: "x" } } })] },
    { ticket: "a", state: "in-flight", agents: [agent({ waiting_for_answer: "01Q" })] },
  ];
  assert.deepEqual(sortTickets(ts).map((t) => t.ticket), ["a", "b", "c", "d"]);
  assert.equal(attention(ts[2]), "blocked");
});

test("only https URLs are links", () => {
  assert.equal(safeUrl("https://github.com/x/y/pull/1"), "https://github.com/x/y/pull/1");
  for (const bad of ["javascript:alert(1)", "http://x", "data:text/html,x", "//x", "", 3, null]) assert.equal(safeUrl(bad), undefined);
});

test("body text is text, and other bodies are shown as JSON, not markup", () => {
  assert.equal(bodyText({ id: "1", from: "a", type: "t", body: { text: "<b>hi</b>" } }), "<b>hi</b>");
  assert.equal(bodyText({ id: "1", from: "a", type: "t", body: { n: 1 } }), '{\n  "n": 1\n}');
});

const m = (id: string, from: string, to: string, type: string, extra: object = {}): Message => ({ id, from, to, type, ...extra });

test("an answer closes the question it follows", () => {
  const log = [m("1", "vmA", "human", "question"), m("2", "vmA", "human", "question"), m("3", "human", "vmA", "answer")];
  assert.equal(openQuestions(log).size, 0);
  assert.deepEqual([...openQuestions(log.slice(0, 2))], ["1", "2"]);
  assert.deepEqual([...openQuestions([...log.slice(0, 1), m("3", "human", "vmB", "answer")])], ["1"]);
  assert.equal(openQuestions([m("1", "vmA", "human", "question", { outcome: "rejected" })]).size, 0);
  // An answer that names its question closes that one only.
  assert.deepEqual([...openQuestions([...log.slice(0, 2), m("3", "human", "vmA", "answer", { refs: ["2"] })])], ["1"]);
});

test("merging messages dedupes by id and keeps order", () => {
  const out = mergeMessages([m("2", "a", "b", "x"), m("1", "a", "b", "x")], [m("2", "a", "b", "x"), m("3", "a", "b", "x")]);
  assert.deepEqual(out.map((x) => x.id), ["1", "2", "3"]);
});

test("feed lines: a refusal is marked", () => {
  const f = feedItem("mime", "1", { from: "vmA", to: "human", type: "finding", outcome: "rejected", reason: "no source" });
  assert.equal(f.kind, "refused");
  assert.match(f.text, /no source/);
  assert.equal(feedItem("regisseur", "2", { event: "ticket.state", ticket: "t", from: "queued", to: "blocked" }).kind, "blocked");
});

test("regisseur's errors and notices are not refusals", () => {
  const kind = (event: string) => feedItem("regisseur", "1", { event, ticket: "t" }).kind;
  assert.equal(kind("error"), "fault");
  assert.equal(kind("not-ready"), "told");
  assert.equal(kind("conflict"), "told");
  assert.equal(kind("turn.ended"), "plain");
});

test("a ticket's messages are found by ROLE:VM endpoints", () => {
  const t: Ticket = { ticket: "t1", agents: [agent({ vm: "c6171bbd" })] };
  assert.ok(related(m("1", "worker:c6171bbd", "human", "question"), t));
  assert.ok(related(m("2", "human", "worker:c6171bbd", "answer"), t));
  assert.ok(related(m("3", "human", "worker:zzzz", "answer", { refs: ["t1"] }), t));
  assert.ok(!related(m("4", "worker:other", "human", "question"), t));
  assert.ok(!related(m("5", "reviewer:c6171bbd", "human", "finding"), t));
});

test("a finished ticket's agents are found by its task in the record", () => {
  const t: Ticket = { ticket: "t1", state: "done", agents: [], work: "https://github.com/o/work" };
  const log = [
    m("1", "system", "worker:c6171bbd", "task", { refs: ["https://github.com/o/work/blob/HEAD/tickets/t1.md"] }),
    m("2", "system", "worker:other", "task", { refs: ["https://github.com/o/work/blob/HEAD/tickets/t2.md"] }),
    m("3", "worker:c6171bbd", "human", "question"),
    m("4", "human", "worker:c6171bbd", "answer"),
    m("5", "worker:other", "human", "question"),
  ];
  const ends = endpoints(t, log);
  assert.deepEqual([...ends], ["worker:c6171bbd"]);
  assert.deepEqual(log.filter((x) => related(x, t, ends)).map((x) => x.id), ["1", "3", "4"]);
});

test("finished tickets are set apart, newest first, those with no time last", () => {
  const ts: Ticket[] = [
    { ticket: "old", state: "done", finished: "2026-01-01T00:00:00Z" },
    { ticket: "q", state: "queued" },
    { ticket: "lost", state: "done" },
    { ticket: "new", state: "cancelled", finished: "2026-02-01T00:00:00Z" },
  ];
  const { open, finished } = splitTickets(ts);
  assert.deepEqual(open.map((t) => t.ticket), ["q"]);
  assert.deepEqual(finished.map((t) => t.ticket), ["new", "old", "lost"]);
});

test("a ULID's time, and how long a wait is said", () => {
  // 2026-11-29T00:00:00Z is 1795910400000 ms.
  const ms = 1795910400000;
  const id = ms.toString(32).padStart(10, "0").toUpperCase().replace(/./g, (c) => "0123456789ABCDEFGHJKMNPQRSTVWXYZ"["0123456789ABCDEFGHIJKLMNOPQRSTUV".indexOf(c)]) + "0".repeat(16);
  assert.equal(ulidTime(id), ms);
  assert.equal(ulidTime("nope"), undefined);
  assert.equal(ulidTime("0".repeat(26)), undefined);
  assert.equal(formatWait(42_000), "42s");
  assert.equal(formatWait(5 * 60_000 + 9_000), "5m");
  assert.equal(formatWait(3 * 3600_000 + 20 * 60_000), "3h 20m");
  assert.equal(formatWait(2 * 86400_000 + 4 * 3600_000), "2d 4h");
  assert.equal(formatWait(-5), "0s");
});

test("the questions waiting are the open tickets' agents' asks, longest wait first", () => {
  const ms = 1795910400000;
  const ulid = (t: number) => t.toString(32).padStart(10, "0").toUpperCase().replace(/./g, (c) => "0123456789ABCDEFGHJKMNPQRSTVWXYZ"["0123456789ABCDEFGHIJKLMNOPQRSTUV".indexOf(c)]) + "0".repeat(16);
  const ts: Ticket[] = [
    { ticket: "new", state: "in-flight", agents: [agent({ waiting_for_answer: ulid(ms + 60_000) })] },
    { ticket: "old", title: "Old one", state: "in-flight", agents: [agent({ waiting_for_answer: ulid(ms) })] },
    { ticket: "busy", state: "in-flight", agents: [agent()] },
    { ticket: "gone", state: "cancelled", agents: [agent({ waiting_for_answer: ulid(ms) })] },
  ];
  const w = waiting(ts, ms + 120_000);
  assert.deepEqual(w.map((x) => [x.ticket, x.waited]), [["old", 120_000], ["new", 60_000]]);
  assert.equal(w[0].title, "Old one");
  assert.equal(waiting([{ ticket: "x", state: "in-flight", agents: [agent({ waiting_for_answer: "not-a-ulid" })] }], ms)[0].waited, undefined);
});

test("timeline rows say who and why, and don't invent fields an old event lacks", () => {
  const nu = timelineRow({ event: "ticket.state", from: "in-flight", to: "blocked", by: "regisseur", why: "agent said so", kind: "question", via: "mime" });
  assert.equal(nu.kind, "blocked");
  assert.equal(nu.title, "in-flight → blocked");
  assert.equal(nu.detail, "(question) · agent said so · via mime");
  const old = timelineRow({ event: "ticket.state", from: "ready", to: "in-flight" });
  assert.equal(old.detail, undefined);
  const t2 = timelineRow({ event: "turn.ended", turn: 2, seconds: 125, tokens: 1500, tokens_in: 100, tokens_out: 200 });
  assert.equal(t2.title, "turn 2 · 2m 5s · 1.5k tokens");
  assert.equal(t2.detail, "100 in, 200 out");
  assert.equal(timelineRow({ event: "turn.ended", turn: 1, seconds: 30, tokens: 900 }).title, "turn 1 · 30s · 900 tokens");
  assert.equal(timelineRow({ event: "agent.spawned", role: "worker", vm: "v1" }).detail, "v1");
  assert.equal(timelineRow({ event: "agent.spawned", role: "worker", vm: "v1", budget: { turns: 10, tokens: 200000 } }).detail, "v1 · budget 10 turns, 200.0k tokens");
});

test("the timeline words an edit and a queueing without saying who twice", () => {
  const edited = timelineRow({ event: "ticket.state", from: "draft", to: "draft", by: "human", via: "viewer", why: "edited by the human, from the web app" });
  assert.equal(edited.title, "edited");
  assert.equal(edited.detail, "by you, from the web app");
  const queued = timelineRow({ event: "ticket.state", from: "draft", to: "queued", by: "human", via: "viewer", why: "queued by the human, from the web app" });
  assert.equal(queued.title, "draft → queued");
  assert.equal(queued.detail, "by you, from the web app");
});

test("a failed check and a conflict are told, an error is a fault, a review links https only", () => {
  assert.equal(timelineRow({ event: "not-ready", kind: "check", reason: "head moved" }).kind, "told");
  assert.equal(timelineRow({ event: "not-ready", reason: "head moved" }).title, "told: check failed (before kinds)");
  assert.equal(timelineRow({ event: "conflict", files: ["a", "b"] }).detail, "a, b");
  assert.equal(timelineRow({ event: "error", error: "502" }).kind, "fault");
  assert.equal(timelineRow({ event: "review", review: "https://github.com/x/y/pull/1", state: "approved" }).url, "https://github.com/x/y/pull/1");
  assert.equal(timelineRow({ event: "review", review: "javascript:alert(1)" }).url, undefined);
  assert.equal(formatSeconds(59.6), "1m 0s");
  assert.equal(turnTokens({}), undefined);
});

test("a draft with an origin says who proposed it, and on which ticket when it's known", async () => {
  const { proposedBy } = await import("./model.ts");
  assert.deepEqual(proposedBy({ ticket: "a", state: "draft", origin: "worker:cfb213e9", origin_ticket: "l3-propose" }), { by: "worker:cfb213e9", on: "l3-propose" });
  assert.deepEqual(proposedBy({ ticket: "a", state: "draft", origin: "worker:cfb213e9", origin_ticket: null }), { by: "worker:cfb213e9" });
  assert.equal(proposedBy({ ticket: "a", state: "draft" }), undefined);
});

test("a turn's row says what it was for, and that it is running until it ends", () => {
  const t = (f?: unknown) => timelineRow({ event: "turn.started", turn: 3, vm: "vm1", ...(f === undefined ? {} : { for: f }) }).title;
  assert.equal(t(["task"]), "turn 3 · the task · running");
  assert.equal(t(["review"]), "turn 3 · a review · running");
  assert.equal(t(["answer", "note"]), "turn 3 · your answer and your note · running");
  assert.equal(t(["whatever"]), "turn 3 · whatever · running");
  assert.equal(t(), "turn 3 · running");
});

test("the timeline merges a turn's start and end, drops ticket seen, and says written, who once, and reviews", () => {
  const rows = timelineRows([
    { event: "ticket.seen" },
    { event: "ticket.state", to: "draft", by: "human", via: "viewer", why: "written by the human, from the web app" },
    { event: "turn.started", turn: 1, vm: "v", for: ["task"] },
    { event: "turn.ended", turn: 1, vm: "v", seconds: 241, tokens: 86700, tokens_in: 80000, tokens_out: 6700 },
    { event: "turn.started", turn: 2, vm: "v", for: ["review"] },
    { event: "turn.ended", turn: 2, vm: "v", failed: true, seconds: 3, tokens: 10 },
    { event: "turn.started", turn: 3, vm: "v" },
    { event: "ticket.state", from: "in-flight", to: "review", by: "regisseur", why: "ready for review" },
    { event: "review", review: "https://github.com/o/r/pull/130#pullrequestreview-9", state: "commented" },
    { event: "ticket.state", from: "review", to: "in-flight", by: "regisseur", why: "reviewer reviewed it: https://github.com/o/r/pull/130#x" },
  ]);
  assert.deepEqual(rows.map((r) => r.title), ["written", "turn 1 · the task · 4m 1s · 86.7k tokens", "turn 2 failed · a review · 3s · 10 tokens", "turn 3 · running", "in-flight → review", "review on #130 · commented", "back to work: a review"]);
  assert.equal(rows[0].detail, "by you, from the web app");
  assert.equal(rows[1].detail, "80.0k in, 6.7k out");
  assert.equal(rows[2].kind, "fault");
  assert.equal(rows[4].detail, "ready for review");
  assert.equal(rows[5].url, "https://github.com/o/r/pull/130#pullrequestreview-9");
  assert.equal(rows[6].detail, undefined);
});

test("feed rows: a turn is one row, a mime message says its text, regisseur's message rows are dropped", () => {
  const started = feedItem("regisseur", "1", { event: "turn.started", ticket: "lead-1212-0515", vm: "v", turn: 1, at: "2026-12-12T05:15:00Z" });
  assert.equal(started.text, "lead-1212-0515 is taking a turn");
  const ended = feedItem("regisseur", "2", { event: "turn.ended", ticket: "lead-1212-0515", vm: "v", turn: 1, seconds: 3, tokens: 954 });
  assert.equal(ended.text, "lead-1212-0515 took a turn · 3 s · 954 tokens");
  assert.deepEqual(addFeed(addFeed([], [started]), [ended]).map((f) => f.key), [ended.key]);
  assert.equal(addFeed([], [started, feedItem("regisseur", "3", { event: "turn.started", ticket: "t", vm: "other", turn: 1 })]).length, 2);
  assert.equal(feedItemOrNone("regisseur", "4", { event: "message", ticket: "gui-calm-1" }), undefined);
  assert.equal(feedItem("mime", "5", { from: "human", to: "lead:b6dcda8a", type: "note", body: { text: "try again curl to www.cnn.com" } }).text, "human → lead: try again curl to www.cnn.com");
  assert.equal(feedItem("mime", "6", { from: "a", to: "human", type: "question", body: { text: "x".repeat(200) } }).text, `a → human: question · ${"x".repeat(80)}…`);
  // Shapes from the live instance.
  assert.equal(feedItem("regisseur", "r1", { event: "turn.ended", ticket: "gui-calm-2", vm: "7a9559d4", turn: 1, seconds: 1260, tokens: 142100 }).text, "gui-calm-2 took a turn · 21m 0s · 142.1k tokens");
  assert.equal(feedItemOrNone("regisseur", "r2", { event: "ticket.seen", ticket: "gui-calm-2", state: "draft" }), undefined);
  const rv = feedItem("regisseur", "r3", { event: "review", ticket: "gui-calm-1", review: "https://github.com/o/r/pull/130#pullrequestreview-6311755756", state: "commented" });
  assert.equal(rv.text, "gui-calm-1: review on #130 · commented");
  assert.equal(rv.url, "https://github.com/o/r/pull/130#pullrequestreview-6311755756");
  const rfr = feedItem("mime", "m1", { from: "worker:7a9559d4", to: "system", type: "ready-for-review", body: { head: "f26b4a1", pull_request: "https://github.com/o/r/pull/131", summary: "x" } });
  assert.equal(rfr.text, "worker → system: ready-for-review · PR #131");
  assert.equal(feedItem("mime", "m2", { from: "system", to: "worker:7a9559d4", type: "task", body: { text: "**GUI** clean-up\n# part 2" } }).text, "system → worker: task · GUI clean-up part 2");
  assert.equal(feedItem("mime", "m3", { from: "system", to: "w", type: "review", body: { by: "c", pull_request: "https://github.com/o/r/pull/130", review: "https://github.com/o/r/pull/130#r", state: "changes_requested" } }).text, "system → w: review on #130 · changes requested");
  assert.equal(feedItem("mime", "m4", { from: "system", to: "w", type: "conflict", body: { files: ["a", "b"] } }).text, "system → w: conflict · 2 files");
  assert.ok(!feedItem("mime", "m5", { from: "a", to: "b", type: "odd", body: { x: 1 } }).text.includes("{"));
  assert.equal(feedItem("regisseur", "7", { event: "ticket.state", ticket: "gui-calm-1", from: "in-flight", to: "review", pull_request: "https://github.com/o/r/pull/130" }).text, "gui-calm-1 → review · PR #130");
  assert.equal(feedItem("regisseur", "8", { event: "agent.spawned", ticket: "gui-calm-1", role: "worker" }).text, "gui-calm-1: worker started");
  assert.equal(feedItem("regisseur", "9", { event: "agent.removed", ticket: "gui-calm-1", role: "worker" }).text, "gui-calm-1: worker finished");
});

test("a barre refusal falls back to dest and sni, and keeps a name when there is one", () => {
  assert.equal(barreTarget({ dest: "203.0.113.5:443" }), "203.0.113.5:443");
  assert.equal(barreTarget({ dest: "203.0.113.5:443", sni: "x.example" }), "203.0.113.5:443 (x.example)");
  assert.equal(barreTarget({ name: "evil.example", port: 443, dest: "198.18.0.1:443" }), "evil.example:443");
  assert.match(feedItem("barre", "1", { vm: "a", dest: "203.0.113.5:443", reason: "no rule" }).text, /a → 203\.0\.113\.5:443: no rule/);
});

test("the refusal row names the ticket, and the VM only when the ticket is unknown", () => {
  const e = { event: "dns", at: "2026-01-15T12:00:00Z", vm: "b6dcda8a", name: "www.cnn.com", answer: "NXDOMAIN" };
  assert.equal(feedItemOrNone("barre", "1", e, (vm) => (vm === "b6dcda8a" ? "lead-1212-0515" : undefined))?.text, "barre refused lead-1212-0515 → www.cnn.com: name not allowed");
  assert.match(feedItemOrNone("barre", "1", e)?.text ?? "", /^barre refused b6dcda8a → /);
});

test("a review message shows its link once; other refs stay", () => {
  const pr = "https://github.com/x/y/pull/131";
  assert.deepEqual(visibleRefs({ type: "review", body: { review: pr, state: "approved" }, refs: [pr, "https://example.com/a"] }), ["https://example.com/a"]);
  const rev = `${pr}#pullrequestreview-1`;
  assert.deepEqual(visibleRefs({ type: "review", body: { review: rev, pull_request: pr }, refs: [pr, "https://example.com/a"] }), ["https://example.com/a"], "the field links the review, the ref is the PR");
  assert.deepEqual(visibleRefs({ type: "ready-for-review", body: { pull_request: pr }, refs: [pr] }), []);
  assert.deepEqual(visibleRefs({ type: "conflict", body: { pull_request: pr }, refs: [pr] }), []);
  assert.deepEqual(visibleRefs({ type: "note", body: { pull_request: pr }, refs: [pr] }), [pr]);
});

test("the header's health: a dot when both are up, else one pill naming what is down", () => {
  const up = { available: true };
  const down = (error: string) => ({ available: false, error });
  const both = health({ regisseur: up, mime: up });
  assert.deepEqual(both.down, []);
  assert.ok(!/\bup\b/.test(both.text.replace("regisseur and mime up", "")), "the words are only the accessible name");
  assert.deepEqual(health({ regisseur: up, mime: down("refused") }), { down: ["mime"], text: "mime down", title: "refused" });
  assert.deepEqual(health({ regisseur: down("a"), mime: down("b") }), { down: ["regisseur", "mime"], text: "regisseur and mime down", title: "a; b" });
});

test("questions wait before reviews in Waiting for you, and a review carries its pull request", () => {
  const pr = "https://github.com/o/r/pull/9";
  const ts: Ticket[] = [
    { ticket: "r", state: "review", pull_request: pr, agents: [agent({ vm: "r1", waiting_for_human: { message: "01ARZ3NDEKTSV4RRFFQ69G5FA0", type: "ready-for-review" } })] },
    { ticket: "q", state: "in-flight", agents: [agent({ vm: "q1", waiting_for_human: { message: "01ARZ3NDEKTSV4RRFFQ69G5FAZ", type: "question" }, waiting_for_answer: "01ARZ3NDEKTSV4RRFFQ69G5FAZ" })] },
  ];
  const w = waiting(ts, Date.now());
  assert.deepEqual(w.map((x) => [x.ticket, x.kind]), [["q", "question"], ["r", "review"]]);
  assert.equal(w[1].pull_request, pr);
  assert.equal(attention(ts[0]), "review");
  assert.deepEqual(sortTickets([ts[0], { ticket: "b", state: "blocked", agents: [] }, ts[1]]).map((t) => t.ticket), ["q", "r", "b"]);
});

test("the timeline words the wait", () => {
  assert.equal(timelineRow({ event: "wait.started", type: "ready-for-review", vm: "v" }).title, "waiting for you · review");
  assert.equal(timelineRow({ event: "wait.ended", type: "ready-for-review", why: "review", vm: "v" }).title, "your review arrived");
});

test("Activity and the Timeline say a wake keeps failing, and a woken row says since when", () => {
  const f = { event: "agent.wake-failing", at: "2026-12-17T17:42:00Z", vm: "vmA", ticket: "t-a", error: "no space", retry_seconds: 300 };
  assert.equal(timelineRow(f as never).title, "can't wake: no space, tried every 5 min");
  assert.equal(feedItem("regisseur", "1", f).text, "t-a can't wake: no space, tried every 5 min");
  const w = { event: "agent.woken", at: "2026-12-17T18:00:00Z", vm: "vmA", ticket: "t-a", failing_since: "2026-12-17T17:42:00Z" };
  assert.equal(timelineRow(w as never).title, "woken after failing since 17:42");
  assert.equal(feedItem("regisseur", "2", w).text, "t-a woken after failing since 17:42");
  assert.equal(timelineRow({ ...w, failing_since: undefined } as never).title, "woken");
});

test("a turn cut short by a restart and redone: the first row says cut short, the second redone, with its end", () => {
  const ev = [
    { event: "turn.started", id: "1", at: "2026-12-20T02:45:33Z", vm: "v", turn: 1, for: ["task"] },
    { event: "turn.started", id: "2", at: "2026-12-20T02:46:50Z", vm: "v", turn: 1, for: ["task"], redo: true },
    { event: "turn.ended", id: "3", at: "2026-12-20T02:47:41Z", vm: "v", turn: 1, seconds: 51, tokens: 26628 },
  ];
  const rows = timelineRows(ev as never);
  assert.equal(rows.length, 2);
  assert.equal(rows[0].title, "turn 1 · the task · cut short, regisseur restarted");
  assert.match(rows[1].title, /^turn 1 · the task · redone · 51s · /);
  assert.equal(rows[1].at, "2026-12-20T02:46:50Z");
});

test("a thread is matched by the whole URL of the ticket's file: two work repos with one ticket id don't mix", () => {
  const mine = "https://github.com/o/work";
  const theirs = "https://github.com/p/work";
  const url = (work: string) => `${work}/blob/HEAD/tickets/t1.md`;
  const t: Ticket = { ticket: "t1", state: "done", agents: [], work: mine };
  const log = [
    m("1", "system", "worker:mine", "task", { refs: [url(mine)] }),
    m("2", "system", "worker:theirs", "task", { refs: [url(theirs)] }),
    m("3", "worker:mine", "human", "question"),
    m("4", "worker:theirs", "human", "question"),
    m("5", "lead:v1", "human", "propose-review", { refs: [url(mine)] }),
    m("6", "lead:v2", "human", "propose-review", { refs: [url(theirs)] }),
  ];
  const ends = endpoints(t, log);
  assert.deepEqual([...ends], ["worker:mine"]);
  assert.deepEqual(log.filter((x) => related(x, t, ends)).map((x) => x.id), ["1", "3", "5"]);
  // The other instance's ticket of the same id finds its own.
  const other: Ticket = { ...t, work: theirs };
  const ends2 = endpoints(other, log);
  assert.deepEqual(log.filter((x) => related(x, other, ends2)).map((x) => x.id), ["2", "4", "6"]);
  // A work repo that isn't known matches no URL, whatever the ending.
  assert.deepEqual([...endpoints({ ...t, work: undefined }, log)], []);
  assert.equal(taskUrl(`${mine}/`, "t1"), url(mine));
});

test("the slot count is the used and the total of one host, and of a list of hosts summed", () => {
  assert.deepEqual(slotCount({ max: 2, used: 1, host: { max: 3, used: 2 } }), { used: 2, total: 3 });
  assert.deepEqual(slotCount({ max: 2, used: 1, hosts: [{ max: 3, used: 2 }, { max: 4, used: 1 }] }), { used: 3, total: 7 });
  // A host jete sets no limit on adds no total; a host that is down is still listed.
  assert.deepEqual(slotCount({ max: 2, used: 1, hosts: [{ name: "a", max: 3, used: 2, reachable: true }, { name: "b", max: null, used: 1, reachable: false }] }), { used: 3, total: 3 });
  // Without host numbers (an older regisseur): none, and the chip falls back.
  assert.equal(slotCount({ max: 2, used: 1 }), undefined);
  assert.equal(slotCount(undefined), undefined);
});

test("a queued ticket says why it waits: for a slot, or at its instance's cap", () => {
  assert.equal(waitReason({ ticket: "a", state: "queued", waits: "slots" }, "alpha", 2), "waiting for a slot");
  assert.equal(waitReason({ ticket: "a", state: "queued", waits: "cap" }, "alpha", 2), "waiting: alpha at its cap (2)");
  assert.equal(waitReason({ ticket: "a", state: "queued" }, "alpha", 2), undefined);
  assert.equal(waitReason({ ticket: "a", state: "in-flight", waits: "cap" }, "alpha", 2), undefined);
});

test("the picker counts what waits for you in each other instance, and leaves out those with nothing", () => {
  const asks = (id: string): Ticket => ({ ticket: id, state: "in-flight", agents: [agent({ waiting_for_answer: "which?" })] });
  const reviews = (id: string): Ticket => ({ ticket: id, state: "in-flight", agents: [agent({ waiting_for_human: { message: "m", type: "ready-for-review" } })] });
  const blocked: Ticket = { ticket: "b", state: "blocked" };
  const lists = {
    alpha: [asks("a-1")],
    beta: [asks("b-1"), reviews("b-2"), blocked, { ticket: "b-4", state: "queued" }, { ...asks("done"), state: "done", finished: "2026-01-01T00:00:00Z" }],
    gamma: [{ ticket: "g-1", state: "queued" }],
  };
  assert.equal(waitingForYou(lists.beta), 3);
  assert.deepEqual(pickerCounts(lists, "alpha"), { beta: 3 });
  assert.deepEqual(pickerCounts(lists, "beta"), { alpha: 1 });
  assert.deepEqual(pickerCounts({ alpha: [], beta: undefined }, "gamma"), {});
});
