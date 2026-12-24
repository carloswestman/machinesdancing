// What shoot.mjs answers `/api/*` with, apart from the browser: a fixture file's bodies, or the
// generated day the replay uses. Kept here so a test can run it without a browser.
import { readFileSync } from "node:fs";
import { extname, join } from "node:path";
import { generateDay } from "./generate-day.ts";

export interface Answer {
  status: number;
  body: unknown;
}

/** A fixture is an object keyed by request: `"/api/tickets?finished=20"` (the path and query as the page sends them) or `"/api/tickets"` (any query); the value is the JSON body sent with 200. */
export type Fixture = Record<string, unknown>;

/** The instance a fixture is for: the page puts it in every route (`/api/i/main/tickets`) and a fixture keys its bodies without it. */
export const INSTANCE = "main";

/** `/api/i/<name>/tickets` as `/api/tickets`, which is how a fixture and the generated day are keyed; any other path as it is. */
export function unprefixed(pathname: string): string {
  return pathname.replace(/^\/api\/i\/[^/]+\//, "/api/");
}

/**
 * The answer to `GET <pathname><search>` (`search` with its `?`), or null if it isn't an API path
 * (then the caller serves a file). With a fixture: the exact `path?query` key, then the path's;
 * anything else is a 404 with a body saying so. Without one: `/api/history?day=` is the generated
 * day moved to that day (as measure.mjs answers it), `/api/tickets` is an empty list, the rest 404.
 */
export function answer(pathname: string, search: string, fixture?: Fixture): Answer | null {
  if (!pathname.startsWith("/api/")) return null;
  pathname = unprefixed(pathname);
  // The page asks which instances there are first: the one a fixture is of, unless it says.
  if (pathname === "/api/instances" && !(fixture && Object.hasOwn(fixture, pathname))) return { status: 200, body: { instances: [INSTANCE] } };
  if (fixture) {
    for (const key of [pathname + search, pathname]) {
      if (Object.hasOwn(fixture, key)) return { status: 200, body: fixture[key] };
    }
    return { status: 404, body: { error: `no fixture for ${pathname}${search}` } };
  }
  if (pathname === "/api/history") {
    const day = new URLSearchParams(search).get("day") ?? undefined;
    const lines = generateDay({ day });
    return {
      status: 200,
      body: {
        day,
        truncated: false,
        cap: 50000,
        count: lines.length,
        lines: lines.filter((l) => l.source !== "barre"),
        barre: { available: true, since: null, lines: lines.filter((l) => l.source === "barre") },
      },
    };
  }
  if (pathname === "/api/tickets") return { status: 200, body: { tickets: [] } };
  return { status: 404, body: { error: `no data for ${pathname}${search}` } };
}

/** The live streams (`/api/stream`, `/api/egress/stream`): shoot.mjs closes them, as measure.mjs does. */
export const isStream = (pathname: string): boolean => pathname.startsWith("/api/") && pathname.endsWith("stream");

export const USAGE = "usage: node scripts/shoot.mjs PATH [--widths 1280,390] [--fixture FILE] [--out DIR] [--wait MS] [--viewport-only]";

export interface Options {
  target: string;
  widths: number[];
  fixtureFile?: string;
  out: string;
  wait: number;
  fullPage: boolean;
}

/** Parses shoot.mjs's arguments; throws an Error whose message is the usage for anything it doesn't know (a bare second argument such as a width included). */
export function parseArgs(argv: string[]): Options {
  const o: Options = { target: "", widths: [1280, 390], out: "shots", wait: 1500, fullPage: true };
  const bad = (why: string) => new Error(`${why}\n${USAGE}`);
  let target: string | undefined;
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const val = () => {
      if (i + 1 >= argv.length) throw bad(`${a} needs a value`);
      return argv[++i];
    };
    if (a === "--widths") {
      o.widths = val().split(",").map(Number);
      if (o.widths.some((w) => !(w > 0))) throw bad("bad --widths");
    } else if (a === "--fixture") o.fixtureFile = val();
    else if (a === "--out") o.out = val();
    else if (a === "--wait") {
      o.wait = Number(val());
      if (!(o.wait >= 0)) throw bad("bad --wait");
    } else if (a === "--viewport-only") o.fullPage = false;
    else if (a.startsWith("--")) throw bad(`unknown option ${a}`);
    else if (target === undefined) target = a;
    else throw bad(`unexpected argument ${a}`);
  }
  if (!target?.startsWith("/")) throw bad("PATH must start with /");
  o.target = target;
  return o;
}

const TYPES: Record<string, string> = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".json": "application/json" };

export interface Served {
  status: number;
  type?: string;
  body?: Buffer;
}

/**
 * What to send for `pathname` from `dist`: the file, with the type of the file sent (so `/` and any
 * `…/` is index.html, text/html); a path with `..` is refused (400); a missing path with an
 * extension is 404, one without is the app's page, as the real server does for its routes.
 */
export function serveStatic(dist: string, pathname: string): Served {
  let path: string;
  try {
    path = decodeURIComponent(pathname);
  } catch {
    return { status: 400 };
  }
  if (path.split(/[/\\]/).includes("..") || path.includes("\0")) return { status: 400 };
  const file = path.endsWith("/") ? path + "index.html" : path;
  const read = (f: string) => readFileSync(join(dist, f));
  try {
    return { status: 200, type: TYPES[extname(file)] ?? "application/octet-stream", body: read(file) };
  } catch {
    // A directory that isn't one (`/i/main/`) is the app's page, as the real server has it.
    if (extname(file) && !path.endsWith("/")) return { status: 404 };
    return { status: 200, type: "text/html", body: read("index.html") };
  }
}
