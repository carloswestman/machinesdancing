// The built app, for the tests that drive it in a browser. `npm test` (scripts/test.ts) builds it
// once and says where in WEB_TEST_DIST; a test file run on its own builds it here, into a temporary
// directory removed when the process ends. Building is what takes memory (about 0.5 GB a time), so
// it must not happen once per test file.
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Browser } from "playwright-core";

const web = new URL("..", import.meta.url).pathname;

/** Builds the app into `dir` (emptied first). */
export function buildApp(dir: string): void {
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dir, "--emptyOutDir"], { cwd: web, stdio: "pipe" });
}

/** The directory of the built app: the shared one, or one built now. */
export function testDist(): string {
  if (process.env.WEB_TEST_DIST) return process.env.WEB_TEST_DIST;
  const dir = mkdtempSync(join(tmpdir(), "web-dist-"));
  process.on("exit", () => rmSync(dir, { recursive: true, force: true }));
  buildApp(dir);
  return dir;
}

/**
 * Launches the Chromium in $CHROMIUM (plus $CHROMIUM_ARGS) for a test. One renderer process for all
 * its tabs and no GPU process: six tabs took 1.6 GB with a renderer each, and about 1.0 GB with one.
 */
export function launchChromium(): Promise<Browser> {
  const args = ["--disable-gpu", "--renderer-process-limit=1", ...JSON.parse(process.env.CHROMIUM_ARGS ?? "[]")];
  return chromium.launch({ executablePath: process.env.CHROMIUM, args, headless: true });
}
