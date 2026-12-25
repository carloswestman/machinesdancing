import assert from "node:assert/strict";
import { test } from "node:test";
import type { BarreLine } from "./graph.ts";
import { DEFAULT_SORT, RECENT_LINES, Tally, ago, bytesWord, clickSort, coversWindow, linesOf, sortRows, sparkPoints, type Counted } from "./endpoints.ts";

const H = 3600_000;
const NOW = Date.UTC(2026, 0, 15, 12);
const at = (msAgo: number) => new Date(NOW - msAgo).toISOString();
const L = (msAgo: number, o: BarreLine): BarreLine => ({ at: at(msAgo), vm: "a", ...o });
const tally = (lines: BarreLine[], span = H, bucket = 60_000) => {
  const t = new Tally(NOW - span, NOW, bucket);
  t.addAll(lines);
  return t.rows();
};
const one = (rows: ReturnType<typeof tally>, key: string) => rows.find((r) => r.key === key)!;

test("lookups and connections to one name are one row; refused are counted apart", () => {
  const rows = tally([
    L(50 * 60_000, { event: "dns", name: "x.io", decision: "allow" }),
    L(49 * 60_000, { event: "connect", name: "x.io", port: 443, decision: "allow" }),
    L(48 * 60_000, { event: "connect", name: "x.io", port: 22, decision: "refuse", reason: "port not allowed" }),
    L(47 * 60_000, { event: "close", name: "x.io", port: 443, bytes_up: 100, bytes_down: 900 }),
  ]);
  assert.equal(rows.length, 1);
  const r = rows[0];
  assert.equal(r.key, "x.io");
  assert.equal(r.connections, 3);
  assert.equal(r.refusals, 1);
  assert.equal(r.bytes, 1000);
  assert.deepEqual(r.ports, [22, 443]);
  assert.equal(r.reason, "port not allowed");
  assert.equal(r.last, NOW - 48 * 60_000);
});

test("a line without a name is its address and what the client asked for; no bytes is unknown, not zero", () => {
  const rows = tally([L(1000, { event: "connect", dest: "1.2.3.4:443", sni: "h.io", decision: "allow" }), L(2000, { event: "connect", dest: "5.6.7.8:80", host: "5.6.7.8:80", decision: "allow" })]);
  assert.deepEqual(rows.map((r) => r.key).sort(), ["1.2.3.4:443 (h.io)", "5.6.7.8:80"]);
  assert.equal(rows[0].bytes, undefined);
});

test("the A and AAAA lines of one refused lookup are one refusal", () => {
  const rows = tally([L(5000, { event: "dns", name: "bad.io", decision: "refuse", reason: "name not allowed" }), L(4900, { event: "dns", name: "bad.io", decision: "refuse", reason: "name not allowed" })]);
  assert.equal(rows[0].connections, 1);
  assert.equal(rows[0].refusals, 1);
});

test("buckets: oldest first, the newest line in the last", () => {
  const r = tally([L(30_000, { event: "connect", name: "x.io", decision: "allow" }), L(59.5 * 60_000, { event: "connect", name: "x.io", decision: "refuse" })])[0];
  assert.equal(r.conn.length, 60);
  assert.equal(r.conn[59], 1);
  assert.equal(r.conn[0], 1);
  assert.equal(r.refused[0], 1);
});

test("the window: lines outside it are not counted", () => {
  const lines = [L(30 * 60_000, { event: "connect", name: "in.io" }), L(2 * H, { event: "connect", name: "out.io" })];
  assert.deepEqual(tally(lines).map((r) => r.key), ["in.io"]);
  assert.deepEqual(tally(lines, 24 * H, 30 * 60_000).map((r) => r.key).sort(), ["in.io", "out.io"]);
});

test("new: first seen in the window and not in the day before", () => {
  const rows = tally(
    [
      L(10 * 60_000, { event: "connect", name: "fresh.io" }),
      L(20 * 60_000, { event: "connect", name: "old.io" }),
      L(5 * H, { event: "connect", name: "old.io" }),
      L(30 * H, { event: "connect", name: "ancient.io" }),
      L(10 * 60_000, { event: "connect", name: "ancient.io" }),
    ],
  );
  assert.equal(one(rows, "fresh.io").isNew, true);
  assert.equal(one(rows, "old.io").isNew, false);
  // Last seen more than a day before the window: it is new again.
  assert.equal(one(rows, "ancient.io").isNew, true);
});

test("the server's counts and the lines after them are one table", () => {
  const t = new Tally(NOW - H, NOW, 20 * 60_000);
  const c: Counted = {
    since: NOW - H, until: NOW, bucket: 20 * 60_000, buckets: 3,
    endpoints: [{ key: "x.io", ports: [443], conn: [5, 0, 1], refused: [1, 0, 0], bytes: 50, last: NOW - 30 * 60_000, before: true, reason: "port", agents: ["a"] }],
  };
  t.addCounts(c);
  t.add(L(1000, { event: "connect", name: "x.io", port: 80, vm: "b", decision: "allow" }));
  const r = t.rows()[0];
  assert.deepEqual(r.conn, [5, 0, 2]);
  assert.equal(r.connections, 7);
  assert.equal(r.refusals, 1);
  assert.equal(r.bytes, 50);
  assert.equal(r.isNew, false);
  assert.deepEqual(r.agents, ["a", "b"]);
  assert.deepEqual(r.ports, [80, 443]);
  assert.equal(r.last, NOW - 1000);
});

test("sorts: last seen first by default; volume, refused, name; ties by name; refused not pinned", () => {
  const rows = tally([
    L(1000, { event: "connect", name: "b.io", decision: "allow" }),
    L(2000, { event: "connect", name: "a.io", decision: "allow" }),
    L(3000, { event: "connect", name: "a.io", decision: "allow" }),
    L(60_000, { event: "connect", name: "c.io", decision: "refuse" }),
  ]);
  const keys = (s = DEFAULT_SORT) => sortRows(rows, s).map((r) => r.key);
  assert.deepEqual(keys(), ["b.io", "a.io", "c.io"]);
  assert.deepEqual(keys({ key: "volume", desc: true }), ["a.io", "b.io", "c.io"]);
  assert.deepEqual(keys({ key: "refused", desc: true }), ["c.io", "a.io", "b.io"]);
  assert.deepEqual(keys({ key: "name", desc: false }), ["a.io", "b.io", "c.io"]);
  assert.deepEqual(keys({ key: "name", desc: true }), ["c.io", "b.io", "a.io"]);
  assert.deepEqual(clickSort(DEFAULT_SORT, "volume"), { key: "volume", desc: true });
  assert.deepEqual(clickSort({ key: "volume", desc: true }, "volume"), { key: "volume", desc: false });
  assert.deepEqual(clickSort(DEFAULT_SORT, "name"), { key: "name", desc: false });
});

test("a row opens to its lines, newest first", () => {
  const lines = [L(3000, { name: "x.io", n: 1 }), L(1000, { name: "x.io", n: 2 }), L(2000, { name: "y.io", n: 3 })];
  assert.deepEqual(linesOf(lines, "x.io").map((l) => l.n), [2, 1]);
});

test("when lines alone are enough", () => {
  assert.equal(coversWindow([L(1000, { name: "x" })], NOW - H), true);
  const full = Array.from({ length: RECENT_LINES }, (_, i) => L(i * 60_000, { name: "x" }));
  assert.equal(coversWindow(full, NOW - H), true);
  assert.equal(coversWindow(full, NOW - 7 * 24 * H), false);
});

test("words and lines", () => {
  assert.equal(ago(NOW - 3000, NOW), "just now");
  assert.equal(ago(NOW - 5 * 60_000, NOW), "5 min ago");
  assert.equal(ago(NOW - 3 * H, NOW), "3 h ago");
  assert.equal(ago(NOW - 50 * H, NOW), "2 d ago");
  assert.equal(bytesWord(512), "512 B");
  assert.equal(bytesWord(1500), "1.5 kB");
  assert.equal(bytesWord(3_200_000), "3.2 MB");
  assert.equal(sparkPoints([0, 2], 2, 10, 10), "0,9 10,1");
});

test("the Host column is there with two hosts and absent with one", async () => {
  const { showHosts } = await import("./endpoints.ts");
  const two = tally([L(5000, { event: "connect", name: "x.io", decision: "allow", pool_host: "host-a" }), L(4000, { event: "connect", name: "x.io", decision: "allow", pool_host: "host-b" }), L(3000, { event: "connect", name: "y.io", decision: "allow", pool_host: "host-b" })]);
  assert.deepEqual(one(two, "x.io").hosts, ["host-a", "host-b"]);
  assert.deepEqual(one(two, "y.io").hosts, ["host-b"]);
  assert.equal(showHosts(two), true);
  const single = tally([L(5000, { event: "connect", name: "x.io", decision: "allow" })]);
  assert.deepEqual(single[0].hosts, []);
  assert.equal(showHosts(single), false);
  // The server's counts carry them too.
  const t = new Tally(NOW - H, NOW, 60_000);
  t.addCounts({ since: NOW - H, until: NOW, bucket: 60_000, buckets: 60, endpoints: [{ key: "x.io", ports: [443], conn: [1], refused: [0], bytes: null, last: NOW - 1000, before: false, reason: "", agents: ["a"], hosts: ["host-b"] }] });
  assert.deepEqual(t.rows()[0].hosts, ["host-b"]);
});
