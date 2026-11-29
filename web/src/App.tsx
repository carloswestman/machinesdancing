import { useLive, useTickets } from "./hooks.ts";
import { useRoute, go } from "./route.ts";
import { Slots, Tickets } from "./components/Tickets.tsx";
import { TicketView } from "./components/TicketView.tsx";
import { Feed } from "./components/Feed.tsx";
import { Badge } from "./components/ui.tsx";
import { Now, OverTime } from "./components/Dashboard.tsx";
import { Waiting } from "./components/Actions.tsx";
import { useNow } from "./hooks.ts";
import { waiting } from "./model.ts";

export function App() {
  const route = useRoute();
  const live = useLive();
  const list = useTickets(live.ticks.regisseur);
  const now = useNow(1000);
  return (
    <div className="mx-auto max-w-7xl px-4 py-4">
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
          {live.connected ? <Badge kind="active">live</Badge> : <Badge kind="blocked">{live.why ? `stream lost: ${live.why}` : "connecting…"}</Badge>}
        </div>
      </header>
      <main>
        {route.page === "ticket" ? (
          <TicketView id={route.id} live={live} />
        ) : (
          <div className="space-y-6">
          <Waiting items={waiting(list.data?.tickets ?? [], now)} />
          <Now list={list.data} />
          <div className="grid gap-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
            <Tickets state={list} />
            <section aria-labelledby="live-h" className="space-y-3">
              <h2 id="live-h" className="text-lg font-semibold">
                Live
              </h2>
              <Feed items={live.feed} className="h-[70vh]" />
            </section>
          </div>
          <OverTime />
          </div>
        )}
      </main>
    </div>
  );
}
