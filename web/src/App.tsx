import { replayBanner } from "./replay.ts";
import { useLive, usePending, useRooms, useSchedules, useTickets } from "./hooks.ts";
import { GraphPage } from "./components/GraphPage.tsx";
import { useEffect, useMemo, useState } from "react";
import { withRoomWaits } from "./rooms.ts";
import * as api from "./api.ts";
import { pagePath, setInstance } from "./instance.ts";
import { useRoute, useSearch, go, pageHref, redirectOf, replace, switchPath, withInstance, type Route } from "./route.ts";
import { Picker } from "./components/Picker.tsx";
import { Slots, TicketsPage } from "./components/Tickets.tsx";
import { ReadTicket, TicketPage } from "./components/TicketPage.tsx";
import { SchedulePage } from "./components/SchedulePage.tsx";
import { MessagesPage } from "./components/Messages.tsx";
import { hasLeadTab } from "./lead.ts";
import { Health, LiveStatus } from "./components/LiveStatus.tsx";
import { Badge, WatchedNow } from "./components/ui.tsx";
import { Now, OverTime } from "./components/Dashboard.tsx";
import { InstanceConfig } from "./components/InstanceConfig.tsx";
import { useNow } from "./hooks.ts";
import { AvatarWorldProvider } from "./components/Avatar.tsx";

/** What the host's instances are, once the app has asked. */
type Known = { names: string[] } | { error: string } | undefined;

/** The host's instances, asked once; asked again every few seconds while it can't be told. */
function useInstances(): Known {
  const [known, setKnown] = useState<Known>();
  const failed = known && "error" in known;
  useEffect(() => {
    if (known && !failed) return;
    const abort = new AbortController();
    const ask = () => api.instances(abort.signal).then((r) => setKnown({ names: r.instances }), (e) => !abort.signal.aborted && setKnown({ error: e instanceof Error ? e.message : String(e) }));
    const t = setTimeout(ask, failed ? 3000 : 0);
    return () => {
      abort.abort();
      clearTimeout(t);
    };
  }, [known, failed]);
  return known;
}

/**
 * The page. The address says which instance (`/i/<name>/…`); one without a name, from before instances, is
 * replaced by the same page under the first (the only, usually). Each instance's page is its own
 * tree, `key`ed by the name: switching starts it afresh, with no stream, ticket or selection of the other.
 */
export function App() {
  const route = useRoute();
  const known = useInstances();
  const names = known && "names" in known ? known.names : undefined;
  const instance = names && route.instance !== undefined && names.includes(route.instance) ? route.instance : undefined;
  useEffect(() => {
    if (names && names.length && instance === undefined) replace(route.instance === undefined ? withInstance(location.pathname, names[0]) + location.search + location.hash : withInstance("/", names[0]));
  }, [names, instance, route.instance]);
  if (names === undefined || instance === undefined) {
    return (
      <div className="mx-auto max-w-7xl px-4 py-4">
        <h1 className="text-2xl font-semibold tracking-tight">machines dancing</h1>
        {known && "error" in known ? <p role="status" className="mt-4 text-muted">The web app can't say which instances it has: {known.error}.</p> : names && names.length === 0 ? <p role="status" className="mt-4 text-muted">This host has no instance.</p> : null}
      </div>
    );
  }
  return <InstancePage key={instance} name={instance} names={names} route={route} />;
}

function InstancePage({ name, names, route }: { name: string; names: string[]; route: Route }) {
  // Before anything below asks, so its routes are this instance's.
  setInstance(name);
  const live = useLive();
  const fetched = useTickets(live.ticks.regisseur);
  const rooms = useRooms(live.ticks.mime);
  const schedules = useSchedules(live.ticks.regisseur);
  // A question in a ticket's room waits on the human as a direct one does (until regisseur says it).
  const list = useMemo(() => (fetched.data ? { ...fetched, data: { ...fetched.data, tickets: withRoomWaits(fetched.data.tickets, rooms.data, live.posted) } } : fetched), [fetched, rooms.data, live.posted]);
  // The Lead tab's address is the console's.
  const search = useSearch();
  const read = route.page === "ticket" && new URLSearchParams(search).has("read");
  const moved = redirectOf(route, list.data?.tickets, rooms.data, read);
  useEffect(() => {
    if (moved) replace(pagePath(moved, name) + location.search);
  }, [moved, name]);
  const wall = useNow(30_000);
  // The moment watched: the replay's or the time bar's, else the wall clock; to the half minute, so times redraw calmly.
  const watched = Math.floor((live.past ? live.time?.state.at ?? live.graph.now() : wall) / 30_000) * 30_000;
  const world = useMemo(() => ({ choices: list.data?.choices, tickets: list.data?.tickets }), [list.data]);
  const pending = usePending(names, name, live.ticks.regisseur);
  return (
    <WatchedNow.Provider value={watched}>
    <AvatarWorldProvider world={world}>
    <div className="mx-auto max-w-7xl overflow-x-clip px-4 py-4">
      <header className="mb-5 flex flex-wrap items-center justify-between gap-3">
        <h1 className="text-2xl font-semibold tracking-tight">
          <a
            href={pageHref("/")}
            onClick={(e) => {
              e.preventDefault();
              go("/");
            }}
            className="text-fg no-underline"
          >
            machines dancing
          </a>
        </h1>
        <div className="flex flex-wrap items-center gap-2" role="status" aria-label="Connections">
          <Picker names={names} current={name} pending={pending} choose={(n) => go(switchPath(route, n))} />
          <Slots list={list.data} />
          {live.connected ? (
            <LiveStatus replay={!!live.replay} past={live.past} goLive={live.time?.goLive} />
          ) : <span className="flex" title={live.why ?? undefined}><Badge kind="blocked">{live.why ? (live.replay ? live.why : "stream lost") : "connecting…"}</Badge></span>}
          <Health tools={live.tools} />
        </div>
      </header>
      {live.replay && (
        <p role="status" className="mb-4 rounded border border-line px-3 py-2 text-muted">
          {"error" in live.replay ? (
            <>This is a replay, and it can't start: {live.replay.error}.</>
          ) : (
            <>
              <strong className="text-fg">Replay</strong>
              {replayBanner(live.replay.config, live.replay.note).slice("Replay".length)}
            </>
          )}
        </p>
      )}
      <nav aria-label="Pages" className="mb-5 flex gap-1 border-b border-line">
        {([["/", "Graph", route.page === "home"], ["/messages", "Messages", route.page === "messages" || route.page === "lead" || read], ["/tickets", "Tickets", route.page === "tickets" || route.page === "schedule" || (route.page === "ticket" && !read)], ["/dashboard", "Dashboard", route.page === "dashboard"], ["/instance", "Instance", route.page === "instance"]] as const).filter(([href]) => href !== "/messages" || hasLeadTab(list.data?.choices) || !!rooms.data?.length).map(([href, label, on]) => (
          <a
            key={href}
            href={pageHref(href)}
            aria-current={on ? "page" : undefined}
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
              e.preventDefault();
              go(href);
            }}
            className={`-mb-px border-b-2 px-3 py-2 no-underline ${on ? "border-active text-fg" : "border-transparent text-muted"}`}
          >
            {label}
          </a>
        ))}
      </nav>
      <main>
        {route.page === "schedule" ? (
          <SchedulePage name={route.name} state={schedules} choices={list.data?.choices} />
        ) : route.page === "ticket" ? (moved ? null : read ? <ReadTicket ticket={list.data?.tickets.find((t) => t.ticket === route.id)} list={list.data} loading={!list.data} tick={live.ticks.regisseur} /> : <TicketPage ticket={list.data?.tickets.find((t) => t.ticket === route.id)} list={list.data} loading={!list.data} />) : route.page === "dashboard" ? (
          <div className="space-y-6">
            <Now list={list.data} />
            <OverTime />
          </div>
        ) : route.page === "instance" ? (
          <InstanceConfig list={list.data} />
        ) : route.page === "messages" || route.page === "lead" ? (
          <MessagesPage live={live} list={list} rooms={rooms} selected={route.page === "messages" ? route.conversation : undefined} />
        ) : route.page === "home" ? (
          <GraphPage live={live} list={list} />
        ) : (
          <TicketsPage state={list} rooms={rooms.data} schedules={schedules} />
        )}
      </main>
    </div>
    </AvatarWorldProvider>
    </WatchedNow.Provider>
  );
}
