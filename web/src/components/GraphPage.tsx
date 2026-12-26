// The home page: the graph, the same graph as a list, and beside them what needs the human, or a
// summary of what was selected (glance, check; the ticket's page is where to read). In a replay the panel reads the replay's lines (the graph's own store),
// never the live instance, so the page doesn't mix the two.

import { Rail, RailRow } from "./Rail.tsx";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useEvents, useGraphVersion, useMessages, useTicket, type Live, type Loaded } from "../hooks.ts";
import { CANT_WAKE, askable, endpoints, formatWait, isFinished, mergeMessages, openQuestions, related, safeUrl, type Message, type Milestone, type TicketEvent, type TicketList } from "../model.ts";
import { STATE_WORD, hubLabel, nodeId, same, type AgentNode, type Attention, type Edge, type GraphStore, type Hub, type Selection } from "../graph.ts";
import { prLabel } from "../metrics.ts";
import * as write from "../write.ts";
import { go, pageHref, pushedSelection, setSearch, useSearch } from "../route.ts";
import { addedSince, attentionKey, between, doingNow, lastEvents, parseSel, plainState, selParam, withSel } from "../summary.ts";
import { GraphCanvas } from "./GraphCanvas.tsx";
import { Chat } from "./Chat.tsx";
import { AskUnder } from "./Actions.tsx";
import { AgentRow, type RowData } from "./AgentRow.tsx";
import { EgressTable } from "./EgressTable.tsx";
import { Marks, TimeBar } from "./TimeBar.tsx";
import { Link, MEANING, Moment, Notice, Scroll, cn } from "./ui.tsx";

function useWide(): boolean {
  const q = "(min-width: 1024px)";
  const [wide, setWide] = useState(() => window.matchMedia(q).matches);
  useEffect(() => {
    const m = window.matchMedia(q);
    const on = () => setWide(m.matches);
    m.addEventListener("change", on);
    return () => m.removeEventListener("change", on);
  }, []);
  return wide;
}

const KIND_MEANING = { question: MEANING.question, review: MEANING.review, blocked: MEANING.blocked, "wake-failing": MEANING["cant-wake"], refused: MEANING.refused } as const;

/** What needs the human, in the order of weight: the side panel's when nothing is selected, and a box of fixed height on a phone. */
const NEEDS_SHOWN = 12;
/**
 * Drawn again only when what it says changed (`sig`): the page renders every 250 ms in a replay, and
 * the list's glowing rows are dear to paint, so an unchanged list costs nothing.
 */
const NeedsList = memo(
  function NeedsList({ items, onSelect, graph }: { items: Attention[]; onSelect: (a: Attention) => void; graph: GraphStore; sig: string }) {
  const [more, setMore] = useState(false);
  const shown = more ? items.slice(0, 100) : items.slice(0, NEEDS_SHOWN);
  return (
    <section aria-labelledby="needs-h" className="space-y-1.5">
      <h2 id="needs-h" className="text-lg font-semibold">
        Needs you
      </h2>
      {items.length === 0 ? (
        <p className="text-sm text-muted">Nothing is waiting for you, blocked or refused.</p>
      ) : (
        <ul className="space-y-1">
          {shown.map((a, i) => {
            const m = KIND_MEANING[a.kind];
            if (a.kind === "review") {
              const pr = safeUrl(a.pull_request);
              const no = pr ? /\/pull\/(\d+)/.exec(pr)?.[1] : undefined;
              return (
                <li key={`${a.kind}-${a.vm}-${a.at ?? i}-${i}`} data-kind={a.kind}>
                  <div className="panel glow flex w-full min-w-0 flex-wrap items-baseline gap-x-2 gap-y-0.5 px-3 py-2 text-sm" style={{ ["--glow" as string]: m.glow }}>
                    <button type="button" onClick={() => onSelect(a)} className="flex min-w-0 shrink-0 items-baseline gap-2 text-left">
                      <span className={cn("font-semibold", m.text)} aria-hidden>
                        {m.glyph}
                      </span>
                      <span className="font-mono font-semibold">{a.ticket || a.vm}</span>
                    </button>
                    <span aria-hidden>·</span>
                    {pr ? (
                      <a href={pr} target="_blank" rel="noopener noreferrer">
                        {no ? `PR #${no}` : "pull request"} to review
                      </a>
                    ) : (
                      <span>review</span>
                    )}
                    {a.waited !== undefined && (
                      <>
                        <span aria-hidden>·</span>
                        <span className="text-muted">{formatWait(a.waited)}</span>
                      </>
                    )}
                    {a.proposed && a.ticket && (
                      <>
                        <span aria-hidden>·</span>
                        <a
                          href={pageHref(`/tickets/${encodeURIComponent(a.ticket)}`)}
                          onClick={(e) => {
                            if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
                            e.preventDefault();
                            go(`/tickets/${encodeURIComponent(a.ticket ?? "")}`);
                          }}
                        >
                          the lead proposed a review
                        </a>
                      </>
                    )}
                  </div>
                </li>
              );
            }
            return (
              <li key={`${a.kind}-${a.vm}-${a.at ?? i}-${i}`} data-kind={a.kind}>
                <button
                  type="button"
                  onClick={() => onSelect(a)}
                  className={cn("panel glow flex w-full min-w-0 items-baseline gap-2 px-3 text-left text-sm", a.kind === "question" ? "py-2" : "py-1")}
                  style={{ ["--glow" as string]: a.kind === "refused" ? "transparent" : m.glow }}
                >
                  <span className={cn("shrink-0 font-semibold", m.text)}>
                    <span aria-hidden>{m.glyph} </span>
                    {a.kind === "question" ? `${m.label}${a.waited === undefined ? "" : `, ${formatWait(a.waited)}`}` : m.label}
                  </span>
                  <span className="shrink-0 font-mono">{a.ticket || a.vm}</span>
                  <span className="min-w-0 truncate text-muted">{a.kind === "question" ? graph.title(a.ticket ?? "") ?? a.text : a.kind === "wake-failing" ? `· ${a.text}${a.waited === undefined ? "" : ` · for ${formatWait(a.waited)}`}` : a.text}</span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {items.length > NEEDS_SHOWN && (
        <button type="button" className="btn !py-1 text-xs" aria-expanded={more} onClick={() => setMore(!more)}>
          {more ? `Show only the first ${NEEDS_SHOWN}` : `Show the other ${Math.min(items.length, 100) - NEEDS_SHOWN}`}
        </button>
      )}
    </section>
  );
  },
  (a, b) => a.sig === b.sig && a.onSelect === b.onSelect,
);

/** The last milestones, newest first: a line opens its ticket's summary, as its node does, or the ticket's page if the agent is gone. Drawn again only when the lines change. */
const Recent = memo(
  function Recent({ items, onOpen }: { items: Milestone[]; onOpen: (m: Milestone) => void; sig: string }) {
    return (
      <section aria-labelledby="recent-h" className="mt-4 space-y-1.5">
        <h2 id="recent-h" className="text-lg font-semibold">
          Recent
        </h2>
        {items.length === 0 ? (
          <p className="text-sm text-muted">Nothing in the last day.</p>
        ) : (
          <div className="panel p-3">
            <Rail label="Recent">
              {items.map((m, i) => (
                <RailRow key={m.key} kind={m.meaning} at={new Date(m.at).toISOString()} prevAt={i > 0 ? new Date(items[i - 1].at).toISOString() : undefined} detail={m.meaning === "quiet" ? undefined : m.detail}>
                  <button type="button" onClick={() => onOpen(m)} className="min-w-0 rounded text-left hover:bg-line/30">
                    <span className="mr-2 font-mono font-normal text-fg">{m.ticket}</span>{" "}
                    {m.what}
                  </button>
                </RailRow>
              ))}
            </Rail>
          </div>
        )}
      </section>
    );
  },
  (a, b) => a.sig === b.sig && a.onOpen === b.onOpen,
);

function StateWord({ n, now }: { n: AgentNode; now: number }) {
  const w = STATE_WORD[n.state];
  const m = n.state === "question" || n.state === "review" ? MEANING.question : n.state === "blocked" ? MEANING.blocked : n.state === "turn" ? MEANING.active : MEANING.quiet;
  return (
    <span className={cn("font-semibold", m.text)}>
      <span aria-hidden>{n.parked && n.state === "waiting" ? "◌" : w.glyph} </span>
      {n.parked && n.state === "waiting" ? "" : w.word}
      {n.state === "question" && n.question?.at !== undefined ? `, ${formatWait(Math.max(0, now - n.question.at))}` : ""}
      {n.parked ? `${n.state === "waiting" ? "parked" : " · parked"}${n.parked.since !== undefined ? ` ${formatWait(Math.max(0, now - n.parked.since))}` : ""}${n.parked.reason ? ` · ${n.parked.reason}` : ""}` : ""}
      {n.wakeFailing ? ` · ${CANT_WAKE}` : ""}
    </span>
  );
}

/** The graph as a list: DOM, in the order of weight, with every node and edge reachable by Tab and Enter. */
function GraphList({ graph, selected, onSelect, now }: { graph: GraphStore; selected?: Selection; onSelect: (s: Selection) => void; now: number }) {
  const nodes = graph.ordered(now);
  const hubs: { h: Hub; label: string }[] = [
    { h: "human", label: "human" },
    { h: "system", label: hubLabel("system") },
    { h: "barre", label: hubLabel("barre") },
  ];
  return (
    <section aria-labelledby="list-h" className="min-w-0 space-y-2">
      <h2 id="list-h" className="text-lg font-semibold">
        The graph as a list
      </h2>
      <p className="text-xs text-muted">
        {nodes.length} agent{nodes.length === 1 ? "" : "s"}
      </p>
      <div className="flex flex-wrap gap-2">
        {hubs.map(({ h, label }) => (
          <button key={h} type="button" className="btn" aria-pressed={same(selected, { node: h })} onClick={() => onSelect({ node: h })}>
            {label}
          </button>
        ))}
      </div>
      <Scroll className="panel" max="max-h-[28rem]">
        {nodes.length === 0 ? (
          <p className="p-3 text-sm text-muted">No agent is running.</p>
        ) : (
          <ul className="divide-y divide-line/60">
            {nodes.map((n) => {
              const sel: Selection = { node: n.id, ticket: n.ticket };
              const edges = (["human", "system", "barre"] as Hub[])
                .map((h) => graph.edges.get(`${n.vm}|${h}`))
                .filter((e): e is Edge => !!e && (graph.count(e, now) > 0 || graph.marked(e.lastRefusal, now)))
                .map((e) => ({ id: e.id, vm: e.vm, hub: e.hub, ...graph.counts(e, now), marked: graph.marked(e.lastRefusal, now) }));
              const waited = n.state === "question" && n.question?.at !== undefined ? Math.max(0, now - n.question.at) : undefined;
              const row: RowData = { lead: graph.look(n).tag, ticket: n.ticket, vm: n.vm, id: n.id, state: n.state, waited: waited === undefined ? undefined : formatWait(waited), wakeFailing: n.wakeFailing ? n.wakeFailing.error : undefined, parked: n.parked ? { since: n.parked.since !== undefined ? formatWait(Math.max(0, now - n.parked.since)) : undefined, reason: n.parked.reason } : undefined, reason: n.reason, checked: graph.nodeRefusal(n, now), edges, selected: same(selected, sel) ? "node" : edges.find((e) => same(selected, { edge: e.id, vm: e.vm, hub: e.hub }))?.id };
              return <AgentRow key={n.id} row={row} onSelect={onSelect} />;
            })}
          </ul>
        )}
      </Scroll>
    </section>
  );
}

interface TicketData {
  ticket?: ReturnType<GraphStore["ticket"]>;
  messages?: Message[];
  events?: TicketEvent[];
  errors: string[];
  answer?: (q: Message, text: string) => Promise<void>;
  ask?: (text: string, to?: string) => Promise<void>;
  /** Where the full ticket is; a replay has none (the instance isn't what it plays). */
  openable: boolean;
  complete?: boolean;
}

/**
 * A ticket's data: from the instance on a live page, from the replay's lines on a replay or at a
 * moment of the past. Which one is decided when the panel is made (it is made again when the page
 * goes live or to the past: see `key` in GraphPage), so the hooks below are the same on every render.
 */
function useTicketData(id: string, live: Live): TicketData {
  if (live.past) {
    // eslint-disable-next-line react-hooks/rules-of-hooks
    return useReplayTicket(id, live.graph);
  }
  // eslint-disable-next-line react-hooks/rules-of-hooks
  return useLiveTicket(id, live);
}

function useReplayTicket(id: string, g: GraphStore): TicketData {
  useGraphVersion(g);
  return { ticket: g.ticket(id), messages: g.messages(id), events: g.events(id), errors: [], openable: false };
}

function useLiveTicket(id: string, live: Live): TicketData {
  const t = useTicket(id, live.ticks.regisseur);
  const msgs = useMessages(id, live.ticks.mime);
  const timeline = useEvents(id, live.ticks.regisseur);
  const ticket = t.data?.ticket;
  const [sent, setSent] = useState<Message[]>([]);
  const answer = useCallback(
    async (q: Message, text: string) => {
      const r = await write.answer(id, q.id, text);
      setSent((s) => [...s, { id: r.id, at: new Date().toISOString(), from: "human", to: q.from, type: "answer", refs: [q.id], body: { text } }]);
    },
    [id],
  );
  const ask = useCallback(
    async (text: string, to?: string) => {
      const r = await write.note(id, text, to);
      const target = to ?? (ticket ? askable(ticket)[0] : undefined);
      setSent((s) => [...s, { id: r.id, at: new Date().toISOString(), from: "human", to: target, type: "note", body: { text } }]);
    },
    [id, ticket],
  );
  const all = useMemo<Message[]>(() => {
    const fetched = mergeMessages(msgs.data ?? [], sent);
    const ends = ticket ? endpoints(ticket, fetched, live.mime) : new Set<string>();
    return mergeMessages(fetched, ticket ? live.mime.filter((m) => related(m, ticket, ends)) : []);
  }, [msgs.data, sent, live.mime, ticket]);
  const errors = [t.error && `${t.error.tool ?? "tickets"}: ${t.error.message}`, msgs.error && `messages: ${msgs.error.message}`, timeline.error && `timeline: ${timeline.error.message}`].filter((x): x is string => !!x);
  return { ticket, messages: msgs.data || sent.length ? all : undefined, events: timeline.data?.events, errors, answer: ticket && !isFinished(ticket) ? answer : undefined, ask, openable: true, complete: msgs.complete };
}

function Errors({ errors }: { errors: string[] }) {
  return (
    <>
      {errors.map((e) => (
        <Notice key={e} kind="refused" title={e}>
          Showing what was last seen. The rest of the page keeps working.
        </Notice>
      ))}
    </>
  );
}
/** "Open ticket →": the ticket's page, where its Timeline is. A replay has none (the instance isn't what it plays). */
function OpenTicket({ id }: { id: string }) {
  const path = `/tickets/${encodeURIComponent(id)}`;
  return (
    <a
      href={pageHref(path)}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        go(path);
      }}
    >
      Open ticket <span aria-hidden>→</span>
    </a>
  );
}

function AgentSummary({ id, node, live, now, hosts }: { id: string; node?: AgentNode; live: Live; now: number; hosts: number }) {
  const d = useTicketData(id, live);
  const t = d.ticket;
  const agent = t?.agents?.find((a) => a.vm === node?.vm);
  const events = useMemo(() => lastEvents(d.events ?? []), [d.events]);
  const questions = useMemo(() => {
    const open = openQuestions(d.messages ?? []);
    return (d.messages ?? []).filter((m) => open.has(m.id) && m.to === "human");
  }, [d.messages]);
  const pr = safeUrl(node?.review?.pull_request ?? t?.pull_request);
  return (
    <div className="space-y-3">
      <Errors errors={d.errors} />
      <header className="min-w-0 space-y-1">
        <h3 className="text-lg font-semibold [overflow-wrap:anywhere]">{d.openable ? <OpenTicketTitle id={id} title={t?.title} /> : <><span className="font-mono">{id}</span>{t?.title && <span className="ml-2 font-normal">{t.title}</span>}</>}</h3>
        <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
          {node && <span className="chip">{node.role}</span>}
          {t?.state && <span className="chip">{t.state}</span>}
          {node ? <StateWord n={node} now={now} /> : <span className="text-muted">no agent is running for it</span>}
          {hosts > 1 && agent?.host && <span className="text-xs text-muted">on {agent.host}</span>}
        </p>
      </header>
      {node && !plainState(node) && (
        <section aria-label="Doing now" className="space-y-0.5">
          <h4 className="font-semibold">Now</h4>
          <p className="text-sm [overflow-wrap:anywhere]">{doingNow(node, now)}</p>
        </section>
      )}
      <section aria-label="Last events" className="space-y-0.5">
        <h4 className="font-semibold">Last events</h4>
        {!d.events ? (
          <p className="text-sm text-muted">Loading…</p>
        ) : events.length === 0 ? (
          <p className="text-sm text-muted">No events yet.</p>
        ) : (
          <ul className="space-y-0.5 text-sm">
            {events.map((e) => (
              <li key={e.key} className="flex min-w-0 items-baseline gap-2">
                <Moment at={e.at} className="shrink-0 font-mono text-xs text-muted" />
                <span className="min-w-0 truncate" title={e.title}>
                  {e.title}
                </span>
              </li>
            ))}
          </ul>
        )}
      </section>
      {(questions.length > 0 || node?.review || d.ask) && (
        <section aria-label="Waiting on" className="space-y-1">
          <h4 className="font-semibold">Waits on you</h4>
          {node?.review && (
            <p className="text-sm">
              review{pr ? <>: <Link href={pr}>{prLabel(pr)}</Link></> : ""}
            </p>
          )}
          {questions.length > 0 && <Chat messages={questions} ticket={id} answer={d.answer} />}
          {questions.length === 0 && !node?.review && <p className="text-sm text-muted">Nothing.</p>}
          <AskUnder ticket={d.ticket} ask={d.ask} />
        </section>
      )}
      {d.openable && (
        <p className="text-sm">
          <OpenTicket id={id} />
        </p>
      )}
    </div>
  );
}

function OpenTicketTitle({ id, title }: { id: string; title?: string }) {
  const path = `/tickets/${encodeURIComponent(id)}`;
  return (
    <a
      href={pageHref(path)}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        go(path);
      }}
    >
      {title ?? <span className="font-mono">{id}</span>}
    </a>
  );
}

function EdgeSummary({ id, vm, hub, live }: { id: string; vm: string; hub: Hub; live: Live }) {
  const d = useTicketData(id, live);
  const { count, last } = useMemo(() => between(d.messages ?? [], vm, hub), [d.messages, vm, hub]);
  return (
    <div className="space-y-2">
      <Errors errors={d.errors} />
      {!d.messages ? (
        <p className="text-sm text-muted">Loading…</p>
      ) : (
        <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-sm">
          <dt className="text-muted">Messages</dt>
          <dd className="font-mono">{count}</dd>
          <dt className="text-muted">Last</dt>
          <dd>{last ? <><span className="chip !py-0">{last.type}</span> <Moment at={last.at} className="font-mono text-xs text-muted" /></> : <span className="text-muted">none</span>}</dd>
        </dl>
      )}
      {d.openable && (
        <p className="text-sm">
          <OpenTicket id={id} />
        </p>
      )}
    </div>
  );
}

function HubSummary({ hub, live }: { hub: "human" | "system"; live: Live }) {
  useGraphVersion(live.graph);
  const n = live.past ? live.graph.hubMessagesOf(hub).length : live.mime.filter((m) => m.from === hub || m.to === hub).length;
  return (
    <div className="space-y-1 text-sm">
      <p>{hub === "human" ? "You: the questions agents ask, and what you answer." : "regisseur, the control plane: it speaks as system on the bus."}</p>
      <p>
        <span className="font-mono">{n}</span> <span className="text-muted">{live.past ? "messages up to the moment watched" : "messages since this page was opened"}</span>
      </p>
    </div>
  );
}

function Summary({ sel, live, now, hosts, onClose, count, innerRef }: { sel: Selection; live: Live; now: number; hosts: number; onClose: () => void; count: number; innerRef: React.RefObject<HTMLDivElement | null> }) {
  const g = live.graph;
  let title: string;
  let body: React.ReactNode;
  if ("edge" in sel) {
    title = sel.hub === "barre" ? `Egress of ${sel.vm}` : `Messages between ${sel.vm} and ${sel.hub}`;
    const ticket = sel.ticket ?? g.nodes.get(sel.vm)?.ticket;
    body = sel.hub === "barre" ? <EgressTable vm={sel.vm} live={live} /> : ticket ? <EdgeSummary id={ticket} vm={sel.vm} hub={sel.hub} live={live} /> : <p className="text-sm text-muted">This agent is gone.</p>;
  } else if (sel.node === "human" || sel.node === "system") {
    title = hubLabel(sel.node);
    body = <HubSummary hub={sel.node} live={live} />;
  } else if (sel.node === "barre") {
    title = hubLabel("barre");
    body = <EgressTable live={live} />;
  } else {
    const node = [...g.nodes.values()].find((n) => n.id === sel.node);
    title = sel.ticket || node?.ticket || node?.vm || sel.node;
    const ticket = sel.ticket ?? node?.ticket;
    body = ticket ? (
      <AgentSummary id={ticket} node={node} live={live} now={now} hosts={hosts} />
    ) : node ? (
      <p className="text-sm text-muted">The ticket of {node.vm} isn&apos;t known yet: no line has named it. Its channels are in the graph.</p>
    ) : (
      <p className="text-sm text-muted">This agent is gone.</p>
    );
  }
  const agent = !("edge" in sel) && body !== null && sel.node.startsWith("agent:");
  return (
    <section ref={innerRef} tabIndex={-1} aria-labelledby="panel-h" className="panel min-w-0 space-y-3 p-3 outline-none focus-visible:outline-active lg:h-full lg:overflow-auto">
      <div className="flex items-baseline justify-between gap-2">
        <h2 id="panel-h" className={cn("min-w-0 text-lg font-semibold [overflow-wrap:anywhere]", agent && "sr-only")}>
          <span className="font-mono">{title}</span>
        </h2>
        <button type="button" className="btn ml-auto shrink-0" title="Escape does the same" onClick={onClose}>
          <span aria-hidden>← </span>
          Needs you{count > 0 ? ` · ${count}` : ""}
        </button>
      </div>
      {body}
    </section>
  );
}

export const GraphPage = memo(function GraphPage({ live, list }: { live: Live; list: Loaded<TicketList> }) {
  const g = live.graph;
  const version = useGraphVersion(g);
  const wide = useWide();
  const hosts = list.data?.slots?.hosts?.length ?? 1;
  const [showGraph, setShowGraph] = useState(false);
  const search = useSearch();
  const panel = useRef<HTMLDivElement>(null);
  const [now, setNow] = useState(g.now());
  useEffect(() => {
    // Kept by the graph for when the page goes live again; a page in the past ignores it.
    if (list.data) {
      g.setChoices(list.data.choices);
      g.syncTickets(list.data.tickets);
    }
  }, [list.data, g]);
  useEffect(() => {
    setNow(g.now());
    const t = setInterval(() => setNow(g.now()), 1000);
    return () => clearInterval(t);
  }, [g, version]);
  // The selection is in the address (`?sel=`): Back closes it, a reload keeps it, a link opens it.
  const sel = useMemo<Selection | undefined>(() => {
    const s = parseSel(new URLSearchParams(search).get("sel"));
    if (!s) return undefined;
    const vm = "edge" in s ? s.vm : s.node.startsWith("agent:") ? s.node.slice(6) : undefined;
    const ticket = vm === undefined ? undefined : g.nodes.get(vm)?.ticket;
    return ticket ? { ...s, ticket } : s;
  }, [search, g, version]); // eslint-disable-line react-hooks/exhaustive-deps
  const select = useCallback((s: Selection) => {
    // From nothing a new entry, so Back is one step to Needs you; from another selection, the same entry.
    setSearch(withSel(location.search, s), new URLSearchParams(location.search).has("sel") ? "replace" : "push");
    // The summary is where the eye and the keyboard go next.
    setTimeout(() => {
      panel.current?.focus();
      panel.current?.scrollIntoView({ block: "nearest" });
    }, 0);
  }, []);
  const close = useCallback(() => {
    if (pushedSelection()) history.back();
    else setSearch(withSel(location.search, undefined), "replace");
  }, []);
  // The list is made again once a second at most (a replay changes every wait many times a second).
  const listItems = useMemo(() => g.attention(now), [now, g]); // eslint-disable-line react-hooks/exhaustive-deps
  // What was in Needs you when the summary opened, to count what came after.
  const opened = useRef<Set<string> | null>(null);
  if (!sel) opened.current = null;
  else if (!opened.current) opened.current = new Set(listItems.map(attentionKey));
  const added = sel && opened.current ? addedSince(opened.current, listItems) : 0;
  const showCanvas = wide || showGraph;
  const side = useRef<HTMLDivElement>(null);
  // The needs box is as tall as its content. While the graph is in the past, or catching up to live, it
  // keeps the height it had in the present, so playing moves nothing; the past's needs scroll in it.
  const box = useRef<HTMLDivElement>(null);
  const [held, setHeld] = useState<number | undefined>();
  // Recent (on a phone, under the time bar's list) is held the same way: its rows scroll inside.
  const recentBox = useRef<HTMLDivElement>(null);
  const [heldRecent, setHeldRecent] = useState<number | undefined>();
  const past = !!live.past;
  const catching = !!live.time?.state.busy;
  useLayoutEffect(() => {
    if (past) {
      setHeld((h) => h ?? box.current?.offsetHeight);
      setHeldRecent((h) => h ?? recentBox.current?.offsetHeight);
    } else if (!catching) {
      setHeld(undefined);
      setHeldRecent(undefined);
    }
  }, [past, catching]);
  // Escape goes back from a summary to what needs you (and not out of a field being typed in).
  useEffect(() => {
    if (!sel) return;
    const on = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (e.key !== "Escape" || e.defaultPrevented || t?.closest("input, textarea, select, [contenteditable]")) return;
      close();
    };
    document.addEventListener("keydown", on);
    return () => document.removeEventListener("keydown", on);
  }, [sel, close]);
  const pickRef = useRef<(a: Attention) => void>(() => {});
  const pickStable = useCallback((a: Attention) => pickRef.current(a), []);
  const sig = listItems.map((a) => `${a.kind}|${a.vm}|${a.ticket}|${a.waited === undefined ? "" : formatWait(a.waited)}|${a.kind === "question" ? g.title(a.ticket ?? "") ?? "" : ""}|${a.pull_request ?? ""}|${a.proposed ? 1 : 0}|${a.text}`).join("\n");
  const pick = (a: Attention) => {
    const target = a.target;
    if ("edge" in target) {
      const e = g.edges.get(target.edge);
      if (e) select({ edge: e.id, vm: e.vm, hub: e.hub, ticket: g.nodes.get(e.vm)?.ticket });
    } else {
      const node = [...g.nodes.values()].find((n) => n.id === target.node);
      if (node) select({ node: node.id, ticket: node.ticket });
    }
  };
  pickRef.current = pick;
  const recent = useMemo(() => g.recent(now), [now, g, version]); // eslint-disable-line react-hooks/exhaustive-deps
  const recentSig = recent.map((m) => m.key).join("|");
  const openRef = useRef<(m: Milestone) => void>(() => {});
  const openStable = useCallback((m: Milestone) => openRef.current(m), []);
  openRef.current = (m) => {
    const node = [...g.nodes.values()].find((n) => n.ticket === m.ticket || n.vm === m.vm);
    if (node) select({ node: node.id, ticket: node.ticket || m.ticket });
    else if (live.past) select({ node: nodeId(m.vm ?? m.ticket), ticket: m.ticket });
    else go(`/tickets/${encodeURIComponent(m.ticket)}`);
  };
  const recentList = <Recent items={recent} onOpen={openStable} sig={recentSig} />;
  const summary = sel ? <Summary key={`${live.past ? "past" : "live"}-${selParam(sel)}`} sel={sel} live={live} now={now} hosts={hosts} onClose={close} count={added} innerRef={panel} /> : null;
  return (
    <div className="space-y-3">
      <div className="grid items-start gap-x-6 gap-y-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)] lg:[grid-template-areas:'graph_panel''list_panel']">
        <div className="order-3 min-w-0 lg:order-none lg:[grid-area:list]">
          <GraphList graph={g} selected={sel} onSelect={select} now={now} />
        </div>
        <div className="order-1 min-w-0 lg:order-none lg:[grid-area:graph]">
          {!wide && (
            <button type="button" className="btn mb-2" aria-expanded={showGraph} onClick={() => setShowGraph(!showGraph)}>
              {showGraph ? "Hide the drawing of the graph" : "Show the drawing of the graph"}
            </button>
          )}
          {showCanvas && <GraphCanvas graph={g} selected={sel} onSelect={select} attached={!!live.time} />}
          {live.time && <TimeBar time={live.time} attached={showCanvas} />}
          <p className="mt-1 text-xs text-muted">
            <span aria-hidden>● </span>in a turn · <span aria-hidden>○ </span>waiting · <span aria-hidden>◌ </span>parked · <span aria-hidden>■ </span>blocked · <span aria-hidden>◌ </span>can't wake · <span aria-hidden>? </span>question waiting · <span aria-hidden>✕ </span>refused · <span aria-hidden>∅ </span>gone
          </p>
          {live.time && <Marks time={live.time} />}
        </div>
        {wide ? (
          <div ref={side} data-steady="panel" className="min-w-0 lg:[grid-area:panel] lg:sticky lg:top-4 lg:h-[calc(100vh-2rem)] lg:overflow-auto" aria-live="off">
            {summary ?? (
              <>
                <NeedsList items={listItems} onSelect={pickStable} graph={g} sig={sig} />
                {recentList}
              </>
            )}
          </div>
        ) : (
          // On a phone the summary, or Needs you, is under the time bar; what Needs you gains on catching up to live moves only what is below it (the list).
          <div ref={box} className={cn("order-2 min-w-0", !sel && "max-h-56 overflow-auto")} style={sel || held === undefined ? undefined : { height: held, maxHeight: "none" }} tabIndex={-1}>
            {summary ?? <NeedsList items={listItems} onSelect={pickStable} graph={g} sig={sig} />}
          </div>
        )}
        {!wide && !sel && (
          <div ref={recentBox} className={cn("order-2 min-w-0", heldRecent !== undefined && "overflow-auto")} style={heldRecent === undefined ? undefined : { height: heldRecent }}>
            {recentList}
          </div>
        )}
      </div>
    </div>
  );
});

