import { useLive, useTickets } from "./hooks.ts";
import { GraphPage } from "./components/GraphPage.tsx";
import { useRoute, go } from "./route.ts";
import { Slots, TicketsPage } from "./components/Tickets.tsx";
import { TicketView } from "./components/TicketView.tsx";
import { LeadPage } from "./components/Lead.tsx";
import { LiveStatus } from "./components/LiveStatus.tsx";
import { Badge } from "./components/ui.tsx";
import { Now, OverTime } from "./components/Dashboard.tsx";
import { useNow } from "./hooks.ts";

export function App() {
  const route = useRoute();
  const live = useLive();
  const list = useTickets(live.ticks.regisseur);
  const now = useNow(1000);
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
          {live.connected ? (
            <LiveStatus replay={!!live.replay} past={live.past} goLive={live.time?.goLive} />
          ) : <span className="flex" title={live.why ?? undefined}><Badge kind="blocked">{live.why ? (live.replay ? live.why : "stream lost") : "connecting…"}</Badge></span>}
        </div>
      </header>
      {live.replay && (
        <p role="status" className="mb-4 rounded border border-line px-3 py-2 text-muted">
          {"error" in live.replay ? (
            <>This is a replay, and it can't start: {live.replay.error}.</>
          ) : (
            <>
              <strong className="text-fg">A replay</strong>, not live: {live.replay.config.day === "generated" ? "a made-up day" : `the day ${live.replay.config.day} (UTC)`} at {live.replay.config.speed}× speed. The graph, its list, its panel and its Activity feed are the replay's; the Tickets page, Now, Finished and the dashboard are the instance as it is now, and the live stream isn't open{live.replay.note ? `; ${live.replay.note}` : ""}.
            </>
          )}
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
          <TicketsPage state={list} now={now} />
        )}
      </main>
    </div>
  );
}
