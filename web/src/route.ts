import { useEffect, useState } from "react";
import { getInstance, pagePath } from "./instance.ts";
import { pageFor } from "./board.ts";
import type { Ticket } from "./model.ts";
import type { Room } from "./rooms.ts";

export type Route = ({ page: "home" } | { page: "tickets" } | { page: "lead" } | { page: "messages"; conversation?: string } | { page: "dashboard" } | { page: "instance" } | { page: "ticket"; id: string } | { page: "schedule"; name: string }) & {
  /** The instance in the address (`/i/<name>/…`); none in an address from before instances. */
  instance?: string;
};

/** Splits `/i/<name>/rest` into the name and `/rest`; an address with no instance is its own rest. */
export function split(path: string): { instance?: string; rest: string } {
  const m = /^\/i\/([^/]+)(\/.*)?$/.exec(path);
  if (!m) return { rest: path };
  try {
    return { instance: decodeURIComponent(m[1]), rest: m[2] ?? "/" };
  } catch {
    return { rest: path };
  }
}

export function parse(path: string): Route {
  const { instance, rest } = split(path);
  return { ...parsePage(rest), ...(instance === undefined ? {} : { instance }) } as Route;
}

function parsePage(path: string): Route {
  if (/^\/tickets\/?$/.test(path)) return { page: "tickets" };
  if (/^\/lead\/?$/.test(path)) return { page: "lead" };
  const c = /^\/messages(?:\/([^/]+))?\/?$/.exec(path);
  if (c) {
    try {
      return c[1] === undefined ? { page: "messages" } : { page: "messages", conversation: decodeURIComponent(c[1]) };
    } catch {
      return { page: "messages" };
    }
  }
  if (/^\/dashboard\/?$/.test(path)) return { page: "dashboard" };
  if (/^\/instance\/?$/.test(path)) return { page: "instance" };
  const sch = /^\/tickets\/schedules\/([^/]+)\/?$/.exec(path);
  if (sch) {
    try {
      return { page: "schedule", name: decodeURIComponent(sch[1]) };
    } catch {
      return { page: "home" };
    }
  }
  const m = /^\/tickets\/([^/]+)\/?$/.exec(path);
  if (m) {
    try {
      return { page: "ticket", id: decodeURIComponent(m[1]) };
    } catch {
      return { page: "home" };
    }
  }
  return { page: "home" };
}

/** The address of a page as without instances (`/tickets/t1`, `/`), without its instance. */
export function pageOf(r: Route): string {
  switch (r.page) {
    case "home":
      return "/";
    case "ticket":
      return `/tickets/${encodeURIComponent(r.id)}`;
    case "schedule":
      return `/tickets/schedules/${encodeURIComponent(r.name)}`;
    case "messages":
      // A conversation is one instance's: switching instance goes to the list.
      return "/messages";
    default:
      return `/${r.page}`;
  }
}

/**
 * Where choosing instance `name` goes from `from`: the same page, with what belongs to the other
 * instance dropped. A ticket (or a selected agent) is one instance's, so a ticket's page becomes the
 * instance's tickets.
 */
export function switchPath(from: Route, name: string): string {
  const page = from.page === "ticket" || from.page === "schedule" ? "/tickets" : pageOf(from);
  return pagePath(page, name);
}

/**
 * Where a page that isn't the one goes. The Lead tab's address is the console's. A ticket's page follows its
 * life (`pageFor`): `/tickets/<id>` of one that started is its conversation, `/messages/<id>` of one that hasn't
 * is its document. With the tickets unknown (not yet loaded) a ticket's address stays; one nobody has goes to
 * the conversation, which says there is no such ticket. `read` (`/tickets/<id>?read`) keeps a ticket that started on its document.
 */
export function redirectOf(r: Route, tickets?: Ticket[], rooms?: Room[], read = false): string | undefined {
  if (r.page === "lead") return "/messages";
  // `?read` opens any ticket as a document, from its conversation.
  if (r.page === "ticket" && read) return undefined;
  if (r.page !== "ticket" && !(r.page === "messages" && r.conversation !== undefined)) return undefined;
  if (!tickets) return undefined;
  const id = r.page === "ticket" ? r.id : r.conversation!;
  const t = tickets.find((x) => x.ticket === id);
  const doc = !!t && pageFor(t, rooms) === "document";
  if (r.page === "ticket") return doc ? undefined : `/messages/${encodeURIComponent(id)}`;
  return doc ? `/tickets/${encodeURIComponent(id)}` : undefined;
}

/** The address an old one (from before instances) is replaced by: the same page, under instance `name`. */
export function withInstance(path: string, name: string): string {
  return pagePath(split(path).rest, name);
}

/** Goes to a page of the instance being shown: `go("/tickets/t1")` is `/i/<name>/tickets/t1`. An address that has an instance already is taken as it is. */
export function go(path: string) {
  history.pushState(null, "", split(path).instance === undefined ? pagePath(path, getInstance()) : path);
  window.dispatchEvent(new PopStateEvent("popstate"));
  window.scrollTo(0, 0);
}

/** Replaces the address without a new history entry. */
export function replace(path: string) {
  history.replaceState(null, "", path);
  window.dispatchEvent(new PopStateEvent("popstate"));
}

/** The `href` of a page of the instance being shown. */
export const pageHref = (path: string): string => pagePath(path, getInstance());

export function useRoute(): Route {
  const [path, setPath] = useState(location.pathname);
  useEffect(() => {
    const on = () => setPath(location.pathname);
    window.addEventListener("popstate", on);
    return () => window.removeEventListener("popstate", on);
  }, []);
  return parse(path);
}

/** The address's query, kept current as the page moves (the Graph tab's `?sel=` is in it). */
export function useSearch(): string {
  const [search, setSearch] = useState(location.search);
  useEffect(() => {
    const on = () => setSearch(location.search);
    window.addEventListener("popstate", on);
    return () => window.removeEventListener("popstate", on);
  }, []);
  return search;
}

/** What `setSearch` leaves in `history.state` for an entry it pushed, so closing knows Back goes where the page was. */
const PUSHED = { pushedSelection: true };
export const pushedSelection = (): boolean => (history.state as { pushedSelection?: boolean } | null)?.pushedSelection === true;

/** Sets the query of the page being shown: a new entry (`push`) or the same one (`replace`). */
export function setSearch(search: string, mode: "push" | "replace") {
  const url = location.pathname + search + location.hash;
  if (mode === "push") history.pushState(PUSHED, "", url);
  else history.replaceState(history.state, "", url);
  window.dispatchEvent(new PopStateEvent("popstate"));
}
