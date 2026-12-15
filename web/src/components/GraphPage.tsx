// The home page: what needs the human, the graph, the same graph as a list, and a panel beside it
// for what was selected. In a replay the panel reads the replay's lines (the graph's own store),
// never the live instance, so the page doesn't mix the two.

import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useEgress, useEvents, useGraphVersion, useMessages, useTicket, type Live, type Loaded } from "../hooks.ts";
import { askable, barreReason, barreTarget, collapseLookups, endpoints, formatWait, isFinished, mergeMessages, related, safeUrl, type Message, type TicketEvent, type TicketList } from "../model.ts";
import { STATE_WORD, hubLabel, agentLook, isBarreRefusal, same, type AgentNode, type AgentState, type Attention, type BarreLine, type Edge, type GraphStore, type Hub, type Selection } from "../graph.ts";
import { prLabel } from "../metrics.ts";
import * as write from "../write.ts";
import { go } from "../route.ts";
import { GraphCanvas } from "./GraphCanvas.tsx";
import { Chat } from "./Chat.tsx";
import { AskUnder } from "./Actions.tsx";
import { Timeline } from "./Timeline.tsx";
import { Feed } from "./Feed.tsx";
import { AgentLine } from "./Tickets.tsx";
import { Marks, TimeBar } from "./TimeBar.tsx";
import { Link, MEANING, Notice, Scroll, cn, time } from "./ui.tsx";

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

const KIND_MEANING = { question: MEANING.question, review: MEANING.review, blocked: MEANING.blocked, refused: MEANING.refused } as const;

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
                          href={`/tickets/${encodeURIComponent(a.ticket)}`}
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
                  <span className="min-w-0 truncate text-muted">{a.kind === "question" ? graph.title(a.ticket ?? "") ?? a.text : a.text}</span>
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

interface RowData {
  lead?: boolean;
  ticket: string;
  vm: string;
  id: string;
  state: AgentState;
  waited?: string;
  reason?: string;
  checked: boolean;
  edges: { id: string; vm: string; hub: Hub; count: number; refused: boolean }[];
  /** "node", or the id of the selected edge of this row. */
  selected?: string;
}

/** A row of the list: made of plain values, so it is drawn again only when what it says changed. */
const AgentRow = memo(
  function AgentRow({ row, onSelect }: { row: RowData; onSelect: (s: Selection) => void }) {
    const w = STATE_WORD[row.state];
    const m = row.state === "question" || row.state === "review" ? MEANING.question : row.state === "blocked" ? MEANING.blocked : row.state === "turn" ? MEANING.active : MEANING.quiet;
    return (
      <li className="min-w-0 space-y-1 px-3 py-2 text-sm">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <button type="button" className="min-w-0 break-all text-left font-mono font-semibold text-active underline underline-offset-2" aria-pressed={row.selected === "node"} onClick={() => onSelect({ node: row.id, ticket: row.ticket })}>
            {row.ticket || row.vm}
          </button>
          <span className={cn("font-semibold", m.text)}>
            <span aria-hidden>{w.glyph} </span>
            {w.word}
            {row.waited ? `, ${row.waited}` : ""}
          </span>
          {row.checked && (
            <span className="font-semibold text-refused">
              <span aria-hidden>✕ </span>refused: check failed
            </span>
          )}
          {row.lead && <span className="chip">lead</span>}
          <span className="font-mono text-xs text-muted">{row.vm}</span>
        </div>
        {row.state === "blocked" && row.reason && <p className="text-xs text-muted [overflow-wrap:anywhere]">{row.reason}</p>}
        {row.edges.length > 0 && (
          <div className="flex flex-wrap gap-2 text-xs">
            {row.edges.map((e) => (
              <button key={e.id} type="button" className={cn("chip", e.refused && "text-refused")} aria-pressed={row.selected === e.id} onClick={() => onSelect({ edge: e.id, vm: e.vm, hub: e.hub, ticket: row.ticket })}>
                {e.refused && <span aria-hidden>✕</span>}
                {e.hub === "barre" ? "egress" : `with ${e.hub}`} {e.count}
                {e.refused && <span className="font-semibold"> refused</span>}
              </button>
            ))}
          </div>
        )}
      </li>
    );
  },
  (a, b) => a.onSelect === b.onSelect && JSON.stringify(a.row) === JSON.stringify(b.row),
);

function StateWord({ n, now }: { n: AgentNode; now: number }) {
  const w = STATE_WORD[n.state];
  const m = n.state === "question" || n.state === "review" ? MEANING.question : n.state === "blocked" ? MEANING.blocked : n.state === "turn" ? MEANING.active : MEANING.quiet;
  return (
    <span className={cn("font-semibold", m.text)}>
      <span aria-hidden>{w.glyph} </span>
      {w.word}
      {n.state === "question" && n.question?.at !== undefined ? `, ${formatWait(Math.max(0, now - n.question.at))}` : ""}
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
                .map((e) => ({ id: e.id, vm: e.vm, hub: e.hub, count: graph.count(e, now), refused: graph.marked(e.lastRefusal, now) }));
              const waited = n.state === "question" && n.question?.at !== undefined ? Math.max(0, now - n.question.at) : undefined;
              const row: RowData = { lead: !!agentLook(n).tag, ticket: n.ticket, vm: n.vm, id: n.id, state: n.state, waited: waited === undefined ? undefined : formatWait(waited), reason: n.reason, checked: graph.nodeRefusal(n, now), edges, selected: same(selected, sel) ? "node" : edges.find((e) => same(selected, { edge: e.id, vm: e.vm, hub: e.hub }))?.id };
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

function TicketPanel({ id, node, live, now }: { id: string; node?: AgentNode; live: Live; now: number }) {
  const d = useTicketData(id, live);
  const t = d.ticket;
  return (
    <div className="space-y-3">
      <Errors errors={d.errors} />
      <header className="min-w-0">
        <h3 className="text-lg font-semibold [overflow-wrap:anywhere]">
          <span className="font-mono">{id}</span>
          {t?.title && <span className="ml-2 font-normal">{t.title}</span>}
        </h3>
        <p className="mt-1 flex flex-wrap items-center gap-2 text-sm">
          {t?.state && <span className="chip">{t.state}</span>}
          {node ? <StateWord n={node} now={now} /> : <span className="text-muted">no agent is running for it</span>}
        </p>
        {t?.reason && <p className="mt-1 text-sm text-muted [overflow-wrap:anywhere]">{t.reason}</p>}
        {t?.pull_request && (
          <p className="mt-1 text-sm [overflow-wrap:anywhere]">
            pull request: <Link href={t.pull_request}>{prLabel(t.pull_request)}</Link>
          </p>
        )}
        {d.openable && (
          <p className="mt-1 text-sm">
            <a
              href={`/tickets/${encodeURIComponent(id)}`}
              onClick={(e) => {
                if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
                e.preventDefault();
                go(`/tickets/${encodeURIComponent(id)}`);
              }}
            >
              Open the whole ticket, to stop it or read more
            </a>
          </p>
        )}
      </header>
      {t?.agents?.map((a) => (
        <AgentLine key={a.vm} a={a} />
      ))}
      <section aria-label="Conversation" className="space-y-1">
        <h4 className="font-semibold">Conversation</h4>
        {d.complete === false && <p className="text-xs text-muted">The record is long: only the oldest part of it was searched.</p>}
        {d.messages ? <Chat messages={d.messages} ticket={id} answer={d.answer} className="h-72" /> : <p className="text-sm text-muted">Loading…</p>}
        {d.messages && <AskUnder ticket={d.ticket} ask={d.ask} />}
      </section>
      <section aria-label="Timeline" className="space-y-1">
        <h4 className="font-semibold">Timeline</h4>
        {d.events ? <Timeline events={d.events} pullRequest={t?.pull_request} finished={t ? isFinished(t) : false} /> : <p className="text-sm text-muted">Loading…</p>}
      </section>
    </div>
  );
}

/** The lines of barre's log, as text: nothing a VM wrote is anything but text here. */
export function EgressList({ lines, empty }: { lines: BarreLine[]; empty: string }) {
  if (lines.length === 0) return <p className="text-sm text-muted">{empty}</p>;
  return (
    <Scroll className="panel h-72">
      <ul className="divide-y divide-line/60" aria-label="Egress">
        {lines.map((l, i) => {
          const refused = isBarreRefusal(l);
          const m = refused ? MEANING.refused : MEANING.allowed;
          return (
            <li key={`${l.id ?? i}`} className="flex min-w-0 gap-2 px-3 py-1.5 text-sm">
              <span aria-hidden className={cn("w-4 shrink-0 text-center", m.text)}>
                {m.glyph}
              </span>
              <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
                <span className={cn("mr-1 font-semibold", m.text)}>{refused ? "refused" : "ok"}</span>
                <span className="font-mono">
                  {barreTarget(l)}
                </span>
                {barreReason(l) ? <span className="text-muted"> · {barreReason(l)}</span> : null}
              </span>
              <span className="shrink-0 font-mono text-xs text-muted">{time(typeof l.at === "string" ? l.at : undefined)}</span>
            </li>
          );
        })}
      </ul>
    </Scroll>
  );
}

function EgressPanel({ vm, live }: { vm: string; live: Live }) {
  useGraphVersion(live.graph);
  return live.past ? <EgressBody vm={vm} fetched={undefined} g={live.graph} /> : <LiveEgress vm={vm} live={live} />;
}

function LiveEgress({ vm, live }: { vm: string; live: Live }) {
  const r = useEgress(vm, live.ticks.mime);
  return <EgressBody vm={vm} fetched={r} g={live.graph} />;
}

function EgressBody({ vm, fetched, g }: { vm: string; fetched?: Loaded<{ lines: BarreLine[] }>; g: GraphStore }) {
  const lines = useMemo(() => {
    const byId = new Map<string, BarreLine>();
    for (const l of [...(fetched?.data?.lines ?? []), ...g.egressOf(vm)]) byId.set(String(l.id ?? `${l.at}-${l.name}-${byId.size}`), l);
    return collapseLookups([...byId.values()]).reverse();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fetched?.data, vm, g.version]);
  return (
    <div className="space-y-2">
      {fetched?.error && <Notice kind="refused" title={`barre: ${fetched.error.message}`}>Showing the lines this page has seen.</Notice>}
      <EgressList lines={lines} empty="barre has logged nothing for this VM." />
    </div>
  );
}

function MessagesBetween({ vm, hub, live }: { vm: string; hub: Hub; live: Live }) {
  useGraphVersion(live.graph);
  const id = live.graph.nodes.get(vm)?.ticket;
  if (!id) return <p className="text-sm text-muted">This agent is gone.</p>;
  return <BetweenBody id={id} vm={vm} hub={hub} live={live} />;
}

function BetweenBody({ id, vm, hub, live }: { id: string; vm: string; hub: Hub; live: Live }) {
  const d = useTicketData(id, live);
  const who = (s?: string) => s === `worker:${vm}` || (s?.endsWith(`:${vm}`) ?? false);
  const messages = (d.messages ?? []).filter((m) => (who(m.from) && m.to === hub) || (who(m.to) && m.from === hub));
  return (
    <div className="space-y-2">
      <Errors errors={d.errors} />
      {d.messages ? <Chat messages={messages} ticket={id} className="h-72" /> : <p className="text-sm text-muted">Loading…</p>}
    </div>
  );
}

function HubPanel({ hub, live }: { hub: Hub; live: Live }) {
  useGraphVersion(live.graph);
  const g = live.graph;
  if (hub === "barre") {
    const items = g.refusals.filter((r) => r.kind === "barre" && g.nodes.has(r.vm));
    return (
      <div className="space-y-2">
        <p className="text-sm text-muted">barre is the egress: every connection a VM makes goes through it. Refused ones, the newest first. Pick an agent's egress for its whole log.</p>
        {items.length === 0 ? (
          <p className="text-sm text-muted">No refused connection from the agents here.</p>
        ) : (
          <ul className="panel max-h-72 divide-y divide-line/60 overflow-auto">
            {items.slice(0, 50).map((r, i) => (
              <li key={i} className="px-3 py-1.5 text-sm [overflow-wrap:anywhere]">
                <span className="font-semibold text-refused">
                  <span aria-hidden>✕ </span>refused
                </span>{" "}
                <span className="font-mono">{r.vm}</span> <span className="text-muted">{r.text}</span>
              </li>
            ))}
          </ul>
        )}
      </div>
    );
  }
  const messages = live.past ? g.hubMessagesOf(hub) : live.mime.filter((m) => m.from === hub || m.to === hub);
  return (
    <div className="space-y-2">
      {hub === "system" && <p className="text-sm text-muted">regisseur is the control plane: it speaks as <span className="font-mono">system</span> on the bus.</p>}
      <p className="text-sm text-muted">{live.past ? `The messages to and from ${hub} up to the moment watched.` : `The messages to and from ${hub} since this page was opened.`}</p>
      <Chat messages={messages.slice(-100)} className="h-96" />
    </div>
  );
}

function Panel({ sel, live, now, onClose, back, innerRef }: { sel: Selection; live: Live; now: number; onClose: () => void; back: string; innerRef: React.RefObject<HTMLDivElement | null> }) {
  const g = live.graph;
  let title: string;
  let body: React.ReactNode;
  if ("edge" in sel) {
    title = sel.hub === "barre" ? `Egress of ${sel.vm}` : `Messages between ${sel.vm} and ${sel.hub}`;
    body = sel.hub === "barre" ? <EgressPanel vm={sel.vm} live={live} /> : <MessagesBetween vm={sel.vm} hub={sel.hub} live={live} />;
  } else if (sel.node === "human" || sel.node === "system" || sel.node === "barre") {
    title = hubLabel(sel.node);
    body = <HubPanel hub={sel.node} live={live} />;
  } else {
    const node = [...g.nodes.values()].find((n) => n.id === sel.node);
    title = sel.ticket || node?.vm || sel.node;
    body = sel.ticket ? (
      <TicketPanel id={sel.ticket} node={node} live={live} now={now} />
    ) : node ? (
      <p className="text-sm text-muted">The ticket of {node.vm} isn&apos;t known yet: no line has named it. Its channels are in the graph.</p>
    ) : (
      <p className="text-sm text-muted">This agent is gone.</p>
    );
  }
  return (
    <section ref={innerRef} tabIndex={-1} aria-labelledby="panel-h" className="panel min-w-0 space-y-3 p-3 outline-none focus-visible:outline-active">
      <div className="flex items-baseline justify-between gap-2">
        <h2 id="panel-h" className="min-w-0 text-lg font-semibold [overflow-wrap:anywhere]">
          <span className="font-mono">{title}</span>
        </h2>
        <button type="button" className="btn shrink-0" title="Escape does the same" onClick={onClose}>
          <span aria-hidden>← </span>
          {back}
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
  const [showGraph, setShowGraph] = useState(false);
  const [sel, setSel] = useState<Selection | undefined>();
  const panel = useRef<HTMLDivElement>(null);
  const [now, setNow] = useState(g.now());
  useEffect(() => {
    // Kept by the graph for when the page goes live again; a page in the past ignores it.
    if (list.data) g.syncTickets(list.data.tickets);
  }, [list.data, g]);
  useEffect(() => {
    setNow(g.now());
    const t = setInterval(() => setNow(g.now()), 1000);
    return () => clearInterval(t);
  }, [g, version]);
  const select = useCallback((s: Selection) => {
    setSel(s);
    // The panel is where the eye and the keyboard go next.
    setTimeout(() => {
      panel.current?.focus();
      panel.current?.scrollIntoView({ block: "nearest" });
    }, 0);
  }, []);
  // The list is made again once a second at most (a replay changes every wait many times a second).
  const listItems = useMemo(() => g.attention(now), [now, g]); // eslint-disable-line react-hooks/exhaustive-deps
  const showCanvas = wide || showGraph;
  const side = useRef<HTMLDivElement>(null);
  // The needs box is as tall as its content. While the graph is in the past, or catching up to live, it
  // keeps the height it had in the present, so playing moves nothing; the past's needs scroll in it.
  const box = useRef<HTMLDivElement>(null);
  const [held, setHeld] = useState<number | undefined>();
  const past = !!live.past;
  const catching = !!live.time?.state.busy;
  useLayoutEffect(() => {
    if (past) setHeld((h) => h ?? box.current?.offsetHeight);
    else if (!catching) setHeld(undefined);
  }, [past, catching]);
  // Escape goes back from a ticket's detail to what needs you (and not out of a field being typed in).
  useEffect(() => {
    if (!sel) return;
    const on = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (e.key !== "Escape" || e.defaultPrevented || t?.closest("input, textarea, select, [contenteditable]")) return;
      setSel(undefined);
    };
    document.addEventListener("keydown", on);
    return () => document.removeEventListener("keydown", on);
  }, [sel]);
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
  const seek = useCallback((at: number) => live.time?.seek(at), [live.time]);
  const activity = (
    <section aria-labelledby="live-h" className={cn("min-w-0 space-y-3", wide ? "flex min-h-48 flex-1 flex-col" : "order-4")}>
      <h2 id="live-h" className="text-lg font-semibold">
        Activity
      </h2>
      <Feed items={live.feed} className={wide ? "min-h-0 flex-1" : "h-72"} onPick={live.time ? seek : undefined} />
    </section>
  );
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
            <span aria-hidden>● </span>in a turn · <span aria-hidden>○ </span>waiting · <span aria-hidden>■ </span>blocked · <span aria-hidden>? </span>question waiting · <span aria-hidden>✕ </span>refused · <span aria-hidden>∅ </span>gone
          </p>
          {live.time && <Marks time={live.time} />}
        </div>
        <div ref={side} data-steady="panel" className="order-2 min-w-0 lg:order-none lg:[grid-area:panel] lg:sticky lg:top-4 lg:flex lg:h-[calc(100vh-2rem)] lg:flex-col lg:gap-3" aria-live="off">
          <div className="min-h-0 flex-none space-y-3 lg:max-h-[60%] lg:overflow-auto">
          {sel ? (
            <Panel key={live.past ? "past" : "live"} sel={sel} live={live} now={now} onClose={() => setSel(undefined)} back={wide ? "Needs you" : "Close"} innerRef={panel} />
          ) : wide ? (
            <NeedsList items={listItems} onSelect={pickStable} graph={g} sig={sig} />
          ) : null}
          </div>
          {wide && activity}
        </div>
        {!wide && (
          // On a phone Needs you is under the time bar and the panel, so what it gains on catching up to live moves only what is below it (the list, Activity).
          <div ref={box} className="order-2 max-h-56 min-w-0 overflow-auto" style={held === undefined ? undefined : { height: held, maxHeight: "none" }} tabIndex={-1}>
            <NeedsList items={listItems} onSelect={pickStable} graph={g} sig={sig} />
          </div>
        )}
        {!wide && activity}
      </div>
    </div>
  );
});
