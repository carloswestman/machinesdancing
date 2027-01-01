// `npm test`: builds the app once for all the browser tests (they read it from WEB_TEST_DIST), then
// runs the test files one at a time (`--test-concurrency` is ignored). A test file that builds or drives Chromium takes
// 0.5-1 GB, and a worker's VM has 3 GiB, with the Claude CLI in it: a run killed with 137 means the
// VM ran out of memory. Extra arguments go to `node --test`.
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { buildApp } from "./test-dist.ts";

const dist = mkdtempSync(`${tmpdir()}/web-test-dist-`);
let code = 1;
try {
  buildApp(dist);
  // Whatever was asked, the VM can't hold more than one at a time.
  const args = ["--test", "--test-concurrency=1", ...process.argv.slice(2).filter((a) => !a.startsWith("--test-concurrency"))];
  if (!process.argv.slice(2).some((a) => a.endsWith(".ts"))) args.push("src/**/*.test.ts", "scripts/**/*.test.ts");
  code = spawnSync(process.execPath, args, { stdio: "inherit", env: { ...process.env, WEB_TEST_DIST: dist } }).status ?? 1;
} finally {
  rmSync(dist, { recursive: true, force: true });
}
process.exit(code);
