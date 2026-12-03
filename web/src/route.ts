import { useEffect, useState } from "react";

export type Route = { page: "home" } | { page: "tickets" } | { page: "lead" } | { page: "dashboard" } | { page: "ticket"; id: string };

export function parse(path: string): Route {
  if (/^\/tickets\/?$/.test(path)) return { page: "tickets" };
  if (/^\/lead\/?$/.test(path)) return { page: "lead" };
  if (/^\/dashboard\/?$/.test(path)) return { page: "dashboard" };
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

export function go(path: string) {
  history.pushState(null, "", path);
  window.dispatchEvent(new PopStateEvent("popstate"));
  window.scrollTo(0, 0);
}

export function useRoute(): Route {
  const [path, setPath] = useState(location.pathname);
  useEffect(() => {
    const on = () => setPath(location.pathname);
    window.addEventListener("popstate", on);
    return () => window.removeEventListener("popstate", on);
  }, []);
  return parse(path);
}
