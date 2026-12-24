// Which instance the page is showing. The URL says (`/i/<name>/…`, see route.ts) and the app sets it
// before it draws the instance's page; what reads or writes an instance's state (api.ts, write.ts, the
// stream, the drafts) asks here, so a route is `/api/i/<name>/…` and nothing of one instance is
// kept under another's name. Empty before the app knows: the routes without a name, which the server
// answers for a host with one instance only.

let current = "";

export const getInstance = (): string => current;

export function setInstance(name: string): void {
  current = name;
}

/** `/api/i/<name>` for the instance being shown (`/api` while there is none). */
export const apiBase = (): string => (current ? `/api/i/${encodeURIComponent(current)}` : "/api");

/** The instance's route `path` (`/tickets`): `/api/i/<name>/tickets`. */
export const apiPath = (path: string): string => apiBase() + path;

/** The page's address under the instance: `/i/<name>/tickets`; `path` is the page as without instances (`/` is the instance's root). */
export function pagePath(path: string, name: string = current): string {
  if (!name) return path;
  const base = `/i/${encodeURIComponent(name)}`;
  return path === "/" ? `${base}/` : `${base}${path}`;
}
