import test from "node:test";
import assert from "node:assert/strict";
import { followShared, lockName, type Env } from "./shared.ts";
import type { SseEvent, StreamHandlers } from "./sse.ts";

/** A browser's locks and channels, and a `follow` that records what it follows and lets the test send on it. */
function browser() {
  const held = new Set<string>();
  const lockNames: string[] = [];
  const channels = new Map<string, Set<{ onmessage: ((e: MessageEvent) => void) | null; self: object }>>();
  const channelNames: string[] = [];
  const followed = new Map<string, StreamHandlers>();
  const env: Env = {
    locks: {
      request: (async (name: string, _o: unknown, cb: () => unknown) => {
        lockNames.push(name);
        if (held.has(name)) return;
        held.add(name);
        return cb();
      }) as never,
    } as unknown as LockManager,
    channel: (name) => {
      channelNames.push(name);
      const me = { onmessage: null as ((e: MessageEvent) => void) | null, self: {} };
      const all = channels.get(name) ?? new Set();
      channels.set(name, all);
      all.add(me);
      return {
        set onmessage(f: ((e: MessageEvent) => void) | null) {
          me.onmessage = f;
        },
        postMessage: (data: unknown) => {
          for (const o of all) if (o !== me) queueMicrotask(() => o.onmessage?.({ data } as MessageEvent));
        },
        close: () => void all.delete(me),
      } as unknown as BroadcastChannel;
    },
    follow: (url, h) => {
      followed.set(url, h);
      return () => {};
    },
  };
  return { env, lockNames, channelNames, followed };
}

const tick = () => new Promise((r) => setTimeout(r, 20));
const ev = (id: string): SseEvent => ({ id, event: "regisseur", data: "{}" });

test("the lock and the channel are the instance's: its stream's address is in their names", () => {
  assert.notEqual(lockName("/api/i/a/stream"), lockName("/api/i/b/stream"));
  assert.match(lockName("/api/i/a/stream"), /\/api\/i\/a\/stream$/);
});

test("two tabs on two instances each follow their own stream and share nothing", async () => {
  const b = browser();
  const seenA: string[] = [];
  const seenB: string[] = [];
  const handlers = (into: string[]): StreamHandlers => ({ onConnection: () => {}, onEvent: (e) => void into.push(e.id ?? "") });
  const stopA = followShared("/api/i/a/stream", handlers(seenA), b.env);
  const stopB = followShared("/api/i/b/stream", handlers(seenB), b.env);
  await tick();
  // Neither waited for the other's lock: both hold one, and both follow.
  assert.deepEqual([...b.followed.keys()].sort(), ["/api/i/a/stream", "/api/i/b/stream"]);
  assert.notEqual(b.channelNames[0], b.channelNames[1]);
  assert.notEqual(b.lockNames[0], b.lockNames[1]);
  b.followed.get("/api/i/a/stream")!.onEvent(ev("A1"));
  b.followed.get("/api/i/b/stream")!.onEvent(ev("B1"));
  await tick();
  assert.deepEqual(seenA, ["A1"]);
  assert.deepEqual(seenB, ["B1"]);
  // A second tab on `a` shares a's stream: no second connection, and it has a's events only.
  const seenA2: string[] = [];
  const stopA2 = followShared("/api/i/a/stream", handlers(seenA2), b.env);
  await tick();
  assert.equal(b.followed.size, 2);
  b.followed.get("/api/i/a/stream")!.onEvent(ev("A2"));
  await tick();
  assert.deepEqual(seenA2.filter((x) => x.startsWith("B")), []);
  assert.ok(seenA2.includes("A2"));
  assert.deepEqual(seenA, ["A1", "A2"]);
  stopA();
  stopB();
  stopA2();
});
