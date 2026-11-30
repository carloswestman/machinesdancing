// Writes a generated day as JSON lines, one {source, id, event} per line:
//   node scripts/write-day.ts [--seed N] [--day YYYY-MM-DD] [--tickets N] [FILE]   (standard output without FILE)
import { writeFileSync } from "node:fs";
import { generateDay } from "./generate-day.ts";

const args = process.argv.slice(2);
const opt = (name: string) => {
  const i = args.indexOf(name);
  return i < 0 ? undefined : args.splice(i, 2)[1];
};
const seed = opt("--seed");
const day = opt("--day");
const tickets = opt("--tickets");
const lines = generateDay({ seed: seed === undefined ? undefined : Number(seed), day, tickets: tickets === undefined ? undefined : Number(tickets) });
const text = lines.map((l) => JSON.stringify(l)).join("\n") + "\n";
if (args[0]) writeFileSync(args[0], text);
else process.stdout.write(text);
