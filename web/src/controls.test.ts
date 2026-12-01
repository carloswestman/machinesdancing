import test from "node:test";
import assert from "node:assert/strict";
import { SPEEDS } from "./timebar.ts";
import { DEFAULT_SPEED, SPEED_KEY, SPEED_MEANING, addMonths, dateLabel, dayLabel, monthGrid, moveDay, normalDay, readSpeed, saveSpeed, speedLabel, stepDay } from "./controls.ts";

const WALL = Date.parse("2026-12-01T10:00:00Z"); // Tuesday

test("the speeds and what they mean", () => {
  assert.deepEqual([...SPEEDS], [1, 60, 600, 3600, 14400]);
  assert.deepEqual(SPEEDS.map(speedLabel), ["1×", "60×", "600×", "3600×", "14400×"]);
  assert.deepEqual(SPEEDS.map((s) => SPEED_MEANING[s]), ["real time", "1 min/s", "10 min/s", "1 h/s", "4 h/s"]);
  assert.equal(DEFAULT_SPEED, 600);
});

test("the stored speed is read; anything else is 600×", () => {
  const of = (v: string | null) => ({ getItem: () => v });
  assert.equal(readSpeed(of("3600")), 3600);
  assert.equal(readSpeed(of("1")), 1);
  for (const bad of [null, "10", "", "fast", "600.5", "-60", "NaN", "0x258"]) assert.equal(readSpeed(of(bad)), 600, String(bad));
  assert.equal(readSpeed(undefined), 600);
  assert.equal(readSpeed({ getItem: () => { throw new Error("denied"); } }), 600);
});

test("a speed is saved", () => {
  const m = new Map<string, string>();
  saveSpeed(14400, { setItem: (k, v) => void m.set(k, v) });
  assert.equal(m.get(SPEED_KEY), "14400");
  saveSpeed(60, { setItem: () => { throw new Error("full"); } });
});

test("stepping days: › from yesterday is the last 24 hours and stops; never into the future", () => {
  assert.equal(stepDay("2026-11-30", 1, WALL), undefined);
  assert.equal(stepDay(undefined, 1, WALL), undefined);
  assert.equal(stepDay("2026-12-01", 1, WALL), undefined);
  assert.equal(stepDay("2026-11-28", 1, WALL), "2026-11-29");
  assert.equal(stepDay(undefined, -1, WALL), "2026-11-30");
  assert.equal(stepDay("2026-12-01", -1, WALL), "2026-11-30");
  assert.equal(stepDay("2026-03-01", -1, WALL), "2026-02-28");
  assert.equal(normalDay("2026-12-02", WALL), undefined);
});

test("date labels: the year only when it isn't this year", () => {
  assert.equal(dateLabel("2026-11-30", WALL), "Mon 30 Nov");
  assert.equal(dateLabel("2026-01-01", WALL), "Thu 1 Jan");
  assert.equal(dateLabel("2025-12-31", WALL), "Wed 31 Dec 2025");
  assert.equal(dayLabel(undefined, WALL), "Last 24 hours");
  assert.equal(dayLabel("2026-11-30", WALL), "Mon 30 Nov");
  assert.doesNotMatch(dateLabel("2026-11-30", WALL), /\d{4}-\d\d/);
});

test("the calendar: weeks start Monday, months are added, keys never go past today", () => {
  const g = monthGrid("2026-11-15"); // 1 Nov 2026 is a Sunday
  assert.equal(g[0].indexOf("2026-11-01"), 6);
  assert.equal(g.length, 6);
  assert.ok(g.every((w) => w.length === 7));
  assert.equal(g.flat().filter(Boolean).length, 30);
  assert.equal(addMonths("2026-01-31", 1), "2026-02-28");
  assert.equal(addMonths("2026-01-15", -1), "2025-12-15");
  assert.equal(moveDay("2026-11-30", "ArrowRight", WALL), "2026-12-01");
  assert.equal(moveDay("2026-12-01", "ArrowRight", WALL), "2026-12-01");
  assert.equal(moveDay("2026-11-15", "ArrowDown", WALL), "2026-11-22");
  assert.equal(moveDay("2026-11-15", "PageDown", WALL), "2026-12-01");
  assert.equal(moveDay("2026-11-15", "PageUp", WALL), "2026-10-15");
  assert.equal(moveDay("2026-11-15", "x", WALL), undefined);
});
