import { useRef, type ReactNode } from "react";
import { useLive, useTickets } from "./hooks.ts";
import { GraphPage } from "./components/GraphPage.tsx";
import { useRoute, go } from "./route.ts";
import { Finished, Slots, Tickets } from "./components/Tickets.tsx";
import { TicketView } from "./components/TicketView.tsx";
import { LeadPage } from "./components/Lead.tsx";
import { Feed } from "./components/Feed.tsx";
import { Badge } from "./components/ui.tsx";
import { Now, OverTime } from "./components/Dashboard.tsx";
import { Waiting } from "./components/Actions.tsx";
import { useNow } from "./hooks.ts";
import { splitTickets, waiting } from "./model.ts";
import { stamp } from "./timebar.ts";

export function App() {
  const route = useRoute();
  const live = useLive();
  const list = useTickets(live.ticks.regisseur);
  const now = useNow(1000);
  // The "Not live" banner keeps its place (invisible, with its last text) when playback reaches live, so nothing below it moves.
  const notLive = useRef<ReactNode>(null);
  if (live.time && live.past) {
    notLive.current = (
      <>
        <strong className="text-fg">Not live</strong>: the graph is at {stamp(live.time.state.at)}
        {live.time.state.playing ? `, playing at ${live.time.state.speed}×` : ", paused"}. The graph, its list, its panel and the feed on the graph page show that moment; the Tickets page, Now, Finished and the dashboard are the instance as it is now.{" "}
        <button type="button" className="btn !py-0.5" onClick={live.time.goLive}>
          Go live
        </button>
      </>
    );
  }
  return (
    <div className="mx-auto max-w-7xl overflow-x-clip px-4 py-4">
      <header className="mb-5 flex flex-wrap items-center justify-between gap-3">
        <h1 className="text-2xl font-semibold tracking-tight">
          <a
            href="/"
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
          <Slots list={list.data} />
          {(["regisseur", "mime"] as const).map((s) =>
            live.tools[s].available ? (
              <Badge key={s} kind="allowed">
                {s} up
              </Badge>
            ) : (
              <span key={s} title={live.tools[s].error ?? undefined}>
                <Badge kind="refused">{s} down</Badge>
              </span>
            ),
          )}
          {live.connected ? <Badge kind="active">{live.replay ? "replay" : live.past ? "not live" : "live"}</Badge> : <span className="flex" title={live.why ?? undefined}><Badge kind="blocked">{live.why ? (live.replay ? live.why : "stream lost") : "connecting…"}</Badge></span>}
        </div>
      </header>
      {live.replay && (
        <p role="status" className="mb-4 rounded border border-line px-3 py-2 text-muted">
          {"error" in live.replay ? (
            <>This is a replay, and it can't start: {live.replay.error}.</>
          ) : (
            <>
              <strong className="text-fg">A replay</strong>, not live: {live.replay.config.day === "generated" ? "a made-up day" : `the day ${live.replay.config.day} (UTC)`} at {live.replay.config.speed}× speed. The graph, its list, its panel and the Live feed are the replay's; the Tickets page, Now, Finished and the dashboard are the instance as it is now, and the live stream isn't open{live.replay.note ? `; ${live.replay.note}` : ""}.
            </>
          )}
        </p>
      )}
      {live.time && notLive.current && (
        <p className={`mb-4 rounded border border-line px-3 py-2 text-muted${live.past ? "" : " invisible"}`} aria-live="off" aria-hidden={!live.past}>
          {notLive.current}
        </p>
      )}
      <nav aria-label="Pages" className="mb-5 flex gap-1 border-b border-line">
        {([["/", "Graph", route.page === "home"], ["/lead", "Lead", route.page === "lead"], ["/tickets", "Tickets", route.page === "tickets"], ["/dashboard", "Dashboard", route.page === "dashboard"]] as const).map(([href, label, on]) => (
          <a
            key={href}
            href={href}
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
        {route.page === "ticket" ? (
          <TicketView id={route.id} live={live} choices={list.data?.choices} />
        ) : route.page === "dashboard" ? (
          <div className="space-y-6">
            <Now list={list.data} />
            <OverTime />
          </div>
        ) : route.page === "lead" ? (
          <LeadPage live={live} list={list} />
        ) : route.page === "home" ? (
          <GraphPage live={live} list={list} />
        ) : (
          <div className="space-y-6">
            <Waiting items={waiting(list.data?.tickets ?? [], now)} />
            <div className="grid items-start gap-x-6 gap-y-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
              <Tickets state={list} />
              <section aria-labelledby="live-h" className="min-w-0 space-y-3 lg:sticky lg:top-4 lg:col-start-2 lg:row-span-2 lg:row-start-1">
                <h2 id="live-h" className="text-lg font-semibold">
                  Live
                </h2>
                {live.time && live.past ? (
                  <p className="panel p-3 text-sm text-muted">
                    The live feed is paused while the graph shows a moment of the past. Go live to see it again.
                  </p>
                ) : (
                  <Feed items={live.feed} className="h-72 lg:h-[calc(100vh-7rem)]" />
                )}
              </section>
              <Finished tickets={splitTickets(list.data?.tickets ?? []).finished} choices={list.data?.choices} />
            </div>
          </div>
        )}
      </main>
    </div>
  );
}
