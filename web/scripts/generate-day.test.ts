import { test } from "node:test";
import assert from "node:assert/strict";
import { generateDay, DEFAULT_DAY } from "./generate-day.ts";

const day = generateDay();
const kind = (l: (typeof day)[number]) => String(l.event.event ?? l.event.type);

test("the same seed gives the same day, another seed another", () => {
  assert.equal(JSON.stringify(generateDay({ seed: 7 })), JSON.stringify(generateDay({ seed: 7 })));
  assert.notEqual(JSON.stringify(generateDay({ seed: 7 })), JSON.stringify(generateDay({ seed: 8 })));
});

test("it is one UTC day, in time order, with ids that sort in that order", () => {
  assert.ok(day.length > 3000);
  for (const l of day) assert.ok(String(l.event.at).startsWith(DEFAULT_DAY), String(l.event.at));
  for (let i = 1; i < day.length; i++) {
    assert.ok(day[i - 1].event.at! <= day[i].event.at!, "time order");
    assert.ok(day[i - 1].id < day[i].id, "ids climb");
  }
  assert.equal(new Set(day.map((l) => l.id)).size, day.length);
  for (const l of day) assert.equal(l.id, l.event.id);
});

test("it has every kind of traffic the graph will draw", () => {
  const kinds = new Set(day.map(kind));
  for (const k of ["task", "progress", "question", "answer", "ready-for-review", "not-ready", "review", "conflict", "agent.blocked", "turn.started", "turn.ended", "ticket.state", "agent.spawned"]) assert.ok(kinds.has(k), k);
  assert.ok(day.some((l) => l.source === "mime" && l.event.outcome === "refused"), "mime's refusals");
  assert.ok(day.some((l) => l.source === "barre" && l.event.decision === "refuse"), "barre's refusals");
  const answers = day.filter((l) => l.event.type === "answer");
  for (const a of answers) assert.ok(day.some((q) => q.id === (a.event.refs as string[])[0] && q.event.type === "question"), "an answer names its question");
});

test("many agents at once, more than the instance's 2 slots", () => {
  let now = 0;
  let max = 0;
  for (const l of day) {
    if (l.event.event === "agent.spawned") now += 1;
    if (l.event.event === "agent.removed") now -= 1;
    max = Math.max(max, now);
  }
  assert.ok(max >= 10, `${max} at once`);
  const hours = new Map<string, number>();
  for (const l of day) hours.set(String(l.event.at).slice(11, 13), (hours.get(String(l.event.at).slice(11, 13)) ?? 0) + 1);
  assert.ok(Math.max(...hours.values()) > 3 * (day.length / 24), "a busy hour stands out");
});

test("nothing real: only made-up names, and one fixed text", () => {
  for (const l of day) {
    const s = JSON.stringify(l.event);
    for (const t of s.match(/"ticket":"[^"]*"/g) ?? []) assert.match(t, /^"ticket":"gen-\d{3}"$/);
    for (const t of (l.source === "mime" ? s.match(/"(?:vm|from|to)":"[^"]*"/g) : s.match(/"vm":"[^"]*"/g)) ?? []) assert.match(t, /^"(?:vm|from|to)":"(?:vm-[0-9a-f]+-\d+|worker:vm-[0-9a-f]+-\d+|system|human|ghost|nobody)"$/);
    for (const t of s.match(/"text":"[^"]*"/g) ?? []) assert.match(t, /^"text":"generated( question| answer)?"$/);
  }
});
