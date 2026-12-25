// Made-up lines of barre's for the egress panel's browser test and its screenshots: two agents, a few
// endpoints. Nothing here is from a real agent.
import type { BarreLine } from "../src/graph.ts";

const MIN = 60_000;
const HOUR = 60 * MIN;

/** Lines relative to `now`, oldest first. The VMs are the readme fixture's: 4c1e9a07 and 9b20d5e3. */
export function madeUpLines(now: number): BarreLine[] {
  let n = 0;
  const out: BarreLine[] = [];
  const add = (ago: number, vm: string, o: BarreLine) => out.push({ id: `L${String(++n).padStart(4, "0")}`, at: new Date(now - ago).toISOString(), vm, ...o });
  const A = "4c1e9a07";
  const B = "9b20d5e3";
  // A busy name, a lookup first: 7 lines in the last 24 hours, 2 of them agent B's.
  add(20 * HOUR, A, { event: "dns", name: "registry.npmjs.org", decision: "allow" });
  for (const m of [50, 40, 30, 20]) {
    add(m * MIN, A, { event: "connect", name: "registry.npmjs.org", port: 443, decision: "allow" });
    add(m * MIN - 5000, A, { event: "close", name: "registry.npmjs.org", port: 443, decision: "allow", bytes_up: 1200, bytes_down: 480_000 });
  }
  add(10 * MIN, B, { event: "connect", name: "registry.npmjs.org", port: 443, decision: "allow" });
  add(9 * MIN, B, { event: "dns", name: "registry.npmjs.org", decision: "allow" });
  // Not new: both were there the day before.
  add(30 * HOUR, A, { event: "connect", name: "registry.npmjs.org", port: 443, decision: "allow" });
  add(28 * HOUR, B, { event: "connect", name: "evil.example", port: 443, decision: "refuse", reason: "name not allowed" });
  // Seen a day ago and again 5 hours ago, so not new.
  add(30 * HOUR, A, { event: "connect", name: "api.github.com", port: 443, decision: "allow" });
  for (const h of [5, 4.5, 4]) add(h * HOUR, A, { event: "connect", name: "api.github.com", port: 443, decision: "allow" });
  // B's refusals: two lines.
  add(35 * MIN, B, { event: "connect", name: "evil.example", port: 443, decision: "refuse", reason: "name not allowed" });
  add(25 * MIN, B, { event: "dns", name: "evil.example", decision: "refuse", reason: "name not allowed" });
  // Quieter ones, for more than five rows: all seen the day before too, so not new.
  for (const [name, ago] of [["cdn.example.org", 1.5], ["pypi.org", 2], ["files.pythonhosted.org", 2.5], ["telemetry.example.net", 3]] as const) {
    add(30 * HOUR, A, { event: "connect", name, port: 443, decision: "allow" });
    add(ago * HOUR + 600_000, A, { event: "connect", name, port: 443, decision: "allow" });
    add(ago * HOUR, A, { event: "connect", name, port: 443, decision: "allow" });
  }
  // New: first seen a minute ago.
  add(1 * MIN, A, { event: "connect", name: "new.dev", port: 443, decision: "allow" });
  return out.sort((a, b) => String(a.at).localeCompare(String(b.at)));
}

/** The one line the stream brings while the page is open: agent A's, to the new endpoint. */
export function streamLine(now: number): BarreLine {
  return { id: "stream-1", at: new Date(now).toISOString(), vm: "4c1e9a07", event: "connect", name: "new.dev", port: 443, decision: "allow" };
}
