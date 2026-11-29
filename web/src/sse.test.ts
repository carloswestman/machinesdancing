import test from "node:test";
import assert from "node:assert/strict";
import { SseParser, backoff, follow } from "./sse.ts";

test("parses events split across chunks, with ids, comments and retry", () => {
  const p = new SseParser();
  const out = [
    ...p.push("retry: 2500\n\n: keep-alive\n\nid: r=1;m=2\nevent: reg"),
    ...p.push("isseur\ndata: {\"a\":1}\n"),
    ...p.push("\nevent: status\ndata: x\ndata: y\n\n"),
  ];
  assert.deepEqual(out, [
    { event: "regisseur", data: '{"a":1}', id: "r=1;m=2" },
    { event: "status", data: "x\ny", id: undefined },
  ]);
  assert.equal(p.lastId, "r=1;m=2");
  assert.equal(p.retry, 2500);
});

test("handles CRLF", () => {
  const p = new SseParser();
  assert.deepEqual(p.push("id: 7\r\nevent: a\r\ndata: b\r\n\r\n"), [{ event: "a", data: "b", id: "7" }]);
});

test("backoff doubles to a cap", () => {
  assert.deepEqual([1, 2, 3, 10].map((n) => backoff(n)), [1000, 2000, 4000, 30000]);
});

function streamOf(...chunks: string[]): Response {
  const enc = new TextEncoder();
  return new Response(
    new ReadableStream({
      start(c) {
        for (const x of chunks) c.enqueue(enc.encode(x));
        c.close();
      },
    }),
    { status: 200 },
  );
}

test("reconnects with Last-Event-ID after the stream ends, and after an error status", async () => {
  const seen: (string | undefined)[] = [];
  const events: string[] = [];
  const conn: boolean[] = [];
  let calls = 0;
  const fetchFn = (async (_u: string, init: RequestInit) => {
    seen.push((init.headers as Record<string, string>)["Last-Event-ID"]);
    calls += 1;
    if (calls === 1) return streamOf("retry: 1\n\nid: r=5\nevent: regisseur\ndata: one\n\n");
    if (calls === 2) return new Response("no", { status: 403 });
    return streamOf("id: r=6\nevent: regisseur\ndata: two\n\n");
  }) as unknown as typeof fetch;
  const stop = follow("/api/stream", { onEvent: (e) => events.push(e.data), onConnection: (u) => conn.push(u) }, fetchFn);
  await new Promise((r) => setTimeout(r, 4500));
  stop();
  assert.deepEqual(events.slice(0, 2), ["one", "two"]);
  assert.deepEqual(seen.slice(0, 3), [undefined, "r=5", "r=5"]);
  assert.ok(conn.includes(false));
});
