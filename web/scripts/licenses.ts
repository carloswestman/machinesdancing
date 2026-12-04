// The libraries' versions and licenses, from package-lock.json: listed in
// LICENSES.md, and the build fails on a license that isn't MIT or as
// permissive. Run: node scripts/check-licenses.ts [--write]

export const ALLOWED = new Set([
  "MIT",
  "MIT-0",
  "ISC",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "Apache-2.0",
  "0BSD",
  "BlueOak-1.0.0",
  "CC0-1.0",
  "Unlicense",
]);

export interface Entry {
  name: string;
  version: string;
  license: string;
  dev: boolean;
  optional: boolean;
}

interface Lock {
  packages: Record<string, { version?: string; license?: string | { type?: string }; dev?: boolean; optional?: boolean; link?: boolean }>;
}

export function entries(lock: Lock): Entry[] {
  const out: Entry[] = [];
  for (const [path, p] of Object.entries(lock.packages)) {
    if (path === "") continue;
    const name = path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length);
    const license = typeof p.license === "string" ? p.license : (p.license?.type ?? "UNKNOWN");
    out.push({ name, version: p.version ?? "?", license, dev: !!p.dev, optional: !!p.optional });
  }
  return out.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
}

/** An SPDX expression is allowed if each AND has all its operands allowed and some OR branch is. */
export function allowed(expr: string): boolean {
  const e = expr.replace(/[()]/g, " ").trim();
  return e.split(/\s+OR\s+/).some((alt) => alt.split(/\s+AND\s+/).every((id) => ALLOWED.has(id.trim())));
}

export function violations(list: Entry[]): Entry[] {
  return list.filter((e) => !allowed(e.license));
}

export function render(list: Entry[]): string {
  const rows = list.map(
    (e) => `| ${e.name} | ${e.version} | ${e.license} | ${e.dev ? "build only" : "shipped"}${e.optional ? ", optional platform build" : ""} |`,
  );
  return [
    "# Front end libraries",
    "",
    "Generated from `package-lock.json` by `npm run licenses -- --write`; `npm run build` fails if this",
    "file is out of date, or if a license is not one of: " + [...ALLOWED].join(", ") + ".",
    "",
    "\"Shipped\" means it is in the bundle in `web/dist`; \"build only\" runs on the build machine and is not",
    "in the binary. Fonts: none, the page uses the system's.",
    "",
    "`playwright-core` (Apache-2.0, build only) drives the browser for `scripts/shoot.mjs` and `spike/measure.mjs`.",
    "It is the library only: it downloads no browser. The guest image's headless Chromium (`CHROMIUM`) is the one it drives.",
    "",
    "| Package | Version | License | Use |",
    "|---|---|---|---|",
    ...rows,
    "",
  ].join("\n");
}
