// What shoot.mjs answers `/api/*` with, apart from the browser: a fixture file's bodies, or the
// generated day the replay uses. Kept here so a test can run it without a browser.
import { generateDay } from "./generate-day.ts";

export interface Answer {
  status: number;
  body: unknown;
}

/** A fixture is an object keyed by request: `"/api/tickets?finished=20"` (the path and query as the page sends them) or `"/api/tickets"` (any query); the value is the JSON body sent with 200. */
export type Fixture = Record<string, unknown>;

/**
 * The answer to `GET <pathname><search>` (`search` with its `?`), or null if it isn't an API path
 * (then the caller serves a file). With a fixture: the exact `path?query` key, then the path's;
 * anything else is a 404 with a body saying so. Without one: `/api/history?day=` is the generated
 * day moved to that day (as measure.mjs answers it), `/api/tickets` is an empty list, the rest 404.
 */
export function answer(pathname: string, search: string, fixture?: Fixture): Answer | null {
  if (!pathname.startsWith("/api/")) return null;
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
