import { readFileSync, writeFileSync } from "node:fs";
import { entries, render, violations, ALLOWED } from "./licenses.ts";

const root = new URL("..", import.meta.url);
const lock = JSON.parse(readFileSync(new URL("package-lock.json", root), "utf8"));
const list = entries(lock);
const bad = violations(list);
if (bad.length > 0) {
  console.error("Licenses that are not MIT or as permissive (" + [...ALLOWED].join(", ") + "):");
  for (const e of bad) console.error(`  ${e.name}@${e.version}: ${e.license}`);
  process.exit(1);
}
const file = new URL("LICENSES.md", root);
const want = render(list);
if (process.argv.includes("--write")) {
  writeFileSync(file, want);
  console.log(`LICENSES.md written: ${list.length} packages, all permissive.`);
} else {
  let have = "";
  try {
    have = readFileSync(file, "utf8");
  } catch {}
  if (have !== want) {
    console.error("LICENSES.md is out of date: run `npm run licenses -- --write` and commit it.");
    process.exit(1);
  }
  console.log(`licenses: ${list.length} packages, all permissive, LICENSES.md up to date.`);
}
