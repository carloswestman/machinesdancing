import test from "node:test";
import assert from "node:assert/strict";
import { writer, type Fetch } from "./write.ts";
import { ApiError } from "./model.ts";

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });

function fake(handler: (path: string, init?: RequestInit) => Response) {
  const calls: { path: string; init?: RequestInit }[] = [];
  const f: Fetch = async (path, init) => {
    calls.push({ path, init });
    return handler(path, init);
  };
  return { f, calls };
}

test("a write carries the token in a header, and the token is fetched once", async () => {
  const { f, calls } = fake((p) => (p === "/api/session" ? json(200, { token: "T1" }) : json(200, { id: "A" })));
  const post = writer(f);
  assert.deepEqual(await post("/api/stop", { ticket: "t" }), { id: "A" });
  await post("/api/stop", { ticket: "t" });
  assert.equal(calls.filter((c) => c.path === "/api/session").length, 1);
  const w = calls.find((c) => c.path === "/api/stop")!;
  assert.equal((w.init!.headers as Record<string, string>)["X-CSRF-Token"], "T1");
  assert.equal(w.init!.method, "POST");
  assert.equal(w.init!.body, '{"ticket":"t"}');
  assert.equal(w.init!.credentials, undefined);
});

test("a token the server says is expired is replaced, once", async () => {
  let n = 0;
  const { f, calls } = fake((p, init) => {
    if (p === "/api/session") return json(200, { token: `T${++n}` });
    return (init!.headers as Record<string, string>)["X-CSRF-Token"] === "T2" ? json(200, { id: "A" }) : json(403, { error: "the session token isn't valid: it expired" });
  });
  assert.deepEqual(await writer(f)("/api/answer", {}), { id: "A" });
  assert.equal(calls.length, 4);
});

test("a refusal that isn't about the token is an error with the server's words, and isn't retried", async () => {
  const { f, calls } = fake((p) => (p === "/api/session" ? json(200, { token: "T" }) : json(403, { error: "this isn't the app's own origin" })));
  await assert.rejects(writer(f)("/api/stop", {}), (e: ApiError) => e instanceof ApiError && e.message === "this isn't the app's own origin");
  assert.equal(calls.length, 2);
});

test("what a tool refused is shown with its tool", async () => {
  const { f } = fake((p) => (p === "/api/session" ? json(200, { token: "T" }) : json(422, { error: "breaks the schema", tool: "mime", available: true })));
  await assert.rejects(writer(f)("/api/answer", {}), (e: ApiError) => e.message === "breaks the schema" && e.tool === "mime" && e.available);
});

test("a failed session fetch is tried again by the next write", async () => {
  let n = 0;
  const { f } = fake((p) => (p === "/api/session" ? (++n === 1 ? json(503, { error: "down" }) : json(200, { token: "T" })) : json(200, {})));
  const post = writer(f);
  await assert.rejects(post("/api/stop", {}));
  await post("/api/stop", {});
});

test("a server that can't be reached is said", async () => {
  const post = writer(async () => {
    throw new TypeError("fetch failed");
  });
  await assert.rejects(post("/api/stop", {}), (e: ApiError) => e.tool === "webapp" && !e.available);
});
