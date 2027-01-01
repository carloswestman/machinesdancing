import { Fragment, useId, useMemo, useState } from "react";
import { useEvents, useEventsOf, useInstance, useRoomsMessages, type Live, type Loaded } from "../hooks.ts";
import { isDraft, isFinished, mergeMessages, scheduleOf, type Message, type Ticket, type TicketEvent, type TicketList } from "../model.ts";
import { asReview, postedOf, postingFor, type Posting, type Review, type ReviewPosting } from "../review.ts";
import { ProposedReview } from "./Review.tsx";
import { whoWord } from "../thread.ts";
import { conversations, closedCount, inRoom, members, membersLine, roomOfTicket, standing, ticketConversation, type Conversation, type Room } from "../rooms.ts";
import { deliversPullRequests, isLeadTicket, leadProposed, leadLine, leadRoles, slotLine } from "../lead.ts";
import * as write from "../write.ts";
import { AskUnder } from "./Actions.tsx";
import { Chat } from "./Chat.tsx";
import { followOffered, followShown } from "../follow.ts";
import { Follow, LeadFollows } from "./Follow.tsx";
import { LeadDrafts, LeadStart } from "./Lead.tsx";
import { TicketActions, TicketAgents } from "./TicketFacts.tsx";
import { NeedsYou } from "./NeedsYou.tsx";
import { dismissedOf, needsYou, type Need } from "../needs.ts";
import { MadeBy, WaitReason } from "./Tickets.tsx";
import { Timeline } from "./Timeline.tsx";
import { boxFor } from "../thread.ts";
import { Badge, Moment, Notice, cn } from "./ui.tsx";
import { useConversation } from "./useConversation.ts";
import { go, pageHref } from "../route.ts";
import { pageFor } from "../board.ts";
import { RoleName, useRoleColors } from "../roleColor.tsx";
import { roleHex } from "../roleColor.ts";

/** The room's members in words, as `membersLine` says them, each role's name in its colour. */
export function Members({ room }: { room: Room }) {
  return (
    <>
      {members(room).map((m, i) => (
        <Fragment key={m.who}>
          {i > 0 && " · "}
          {m.role ? <RoleName role={m.role} /> : m.who}
          {m.reads && " (reads)"}
        </Fragment>
      ))}
    </>
  );
}

const open = (key: string) => `/messages/${encodeURIComponent(key)}`;

/** A link that goes within the app, and opens normally with a modifier. */
function AppLink({ to, children, className, current }: { to: string; children: React.ReactNode; className?: string; current?: boolean }) {
  return (
    <a
      href={pageHref(to)}
      aria-current={current ? "true" : undefined}
      className={className}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        go(to);
      }}
    >
      {children}
    </a>
  );
}

/** The list: each conversation's title and id, its role, when it moved, and whether it waits on the human. */
export function List({ items, selected }: { items: Conversation[]; selected?: string }) {
  const colors = useRoleColors();
  if (items.length === 0) return <p className="p-3 text-sm text-muted">No conversations.</p>;
  return (
    <ul aria-label="Conversations" className="divide-y divide-line">
      {items.map((c) => (
        <li key={c.key}>
          <AppLink to={open(c.key)} current={c.key === selected} className={cn("block min-w-0 px-3 py-2 no-underline", c.key === selected ? "bg-raised" : "hover:bg-raised")}>
            <span className="flex items-baseline justify-between gap-2">
              <span className="flex min-w-0 items-baseline gap-2">
                {/* The conversation's role, as a filled dot in its colour (the role's name is in its chip). */}
                {c.role && <span aria-hidden data-role-dot={c.role} className="inline-block h-2.5 w-2.5 shrink-0 rounded-full" style={{ backgroundColor: roleHex(c.role, colors) }} />}
                <span className="min-w-0 truncate font-semibold text-fg">{c.title}</span>
              </span>
              {c.last && <Moment at={c.last} className="shrink-0 text-xs text-muted" />}
            </span>
            <span className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted">
              <span className="font-mono">{c.id}</span>
              {c.role && <RoleName role={c.role} className="chip !py-0" />}
              {c.closed && <span className="chip !py-0">closed</span>}
              {c.waiting && <Badge kind="question">{c.waitFor ?? "waiting for you"}</Badge>}
            </span>
          </AppLink>
        </li>
      ))}
    </ul>
  );
}

/** New conversation: starts a lead (writes its ticket and queues it), then goes to its conversation. */
export function NewConversation({ choices, started, cancel, writeTicket = write.writeTicket }: { choices: TicketList["choices"]; started: (id: string) => void; cancel: () => void; writeTicket?: typeof write.writeTicket }) {
  const roles = leadRoles(choices);
  const [role, setRole] = useState<string>();
  const which = role && roles.includes(role) ? role : roles[0];
  const pick = useId();
  return (
    <section aria-label="New conversation" className="space-y-3">
      <div className="flex items-baseline justify-between gap-2">
        <h2 className="text-xl font-semibold">New conversation</h2>
        <button type="button" className="btn" onClick={cancel}>
          Cancel
        </button>
      </div>
      {roles.length > 1 && (
        <div className="flex items-center gap-2 text-sm">
          <label htmlFor={pick}>Role</label>
          <select id={pick} className="rounded-md border border-line bg-raised p-1" value={which} onChange={(e) => setRole(e.target.value)}>
            {roles.map((r) => (
              <option key={r}>{r}</option>
            ))}
          </select>
        </div>
      )}
      <LeadStart
        key={which}
        choices={choices}
        role={roles.length > 1 ? which : undefined}
        start={async (b) => {
          await writeTicket(b);
          started(b.id);
        }}
      />
    </section>
  );
}

/** What the conversation's proposed reviews need to be posted: whether the instance turns it on, the tickets they review, and which were posted (from those tickets' events). */
function useReviewPosting(all: Message[], tickets: Ticket[] | undefined, live: Live): ReviewPosting {
  const info = useInstance();
  const list = useMemo(() => tickets ?? [], [tickets]);
  const prs = new Set(all.flatMap((m) => asReview(m)?.pullRequest ?? []));
  const reviewed = list.filter((t) => t.pull_request && prs.has(t.pull_request)).map((t) => t.ticket);
  const events = useEventsOf(reviewed, live.ticks.regisseur);
  const enabled = info.data?.post_reviews === true;
  return useMemo(
    () => ({
      enabled,
      tickets: list,
      posted: postedOf(events.data),
      post: async (ticket, proposal, verdict, text) => void (await write.postReview(ticket, proposal, verdict, text)),
    }),
    [enabled, list, events.data],
  );
}

/** The line under the conversation's title: its id, role, state, and, for a scheduled ticket, the schedule that made it. */
export function ConversationFacts({ conv, ticket, cap }: { conv: Conversation; ticket?: Ticket; cap?: number | null }) {
  const schedule = ticket && scheduleOf(ticket);
  return (
    <p className="flex flex-wrap items-center gap-x-2 text-sm text-muted">
      <span className="font-mono">{conv.id}</span>
      {conv.role && <RoleName role={conv.role} className="chip" />}
      {ticket && <WaitReason t={ticket} cap={cap} />}
      {ticket && <span className="chip">{ticket.state}</span>}
      {conv.waiting && <Badge kind="question">{conv.waitFor ?? "waiting for you"}</Badge>}
      {schedule && (
        <span>
          <MadeBy name={schedule} />
        </span>
      )}
    </p>
  );
}

/**
 * The conversation's right pane, in the order of what the human looks for: the agent (is it doing anything), what the
 * conversation needs from them, a link to read the ticket, the timeline, then what the ticket has (the lead's drafts and
 * follows) and Stop.
 */
export function Facts({ ticket, conv, needs, dismiss, timeline, hosts, lead, tickets, messages, rooms, jump, choices, cards }: { choices?: TicketList["choices"]; /** The lead's proposed reviews of this ticket's pull request: their cards, which aren't in this room's thread. */ cards?: { review: Review; from: string; posting?: Posting; dismissed?: boolean }[]; ticket: Ticket; conv: Conversation; needs: Need[]; dismiss: (id: string) => Promise<void>; timeline: Loaded<{ events: TicketEvent[]; truncated?: boolean }>; hosts?: number; lead?: boolean; tickets?: Ticket[]; messages: Message[]; rooms?: Room[]; jump?: (n: Need) => void }) {
  const events = Array.isArray(timeline.data?.events) ? timeline.data.events : undefined;
  return (
    <aside aria-label="Facts" className="min-w-0 space-y-4">
      <TicketAgents ticket={ticket} hosts={hosts} />
      {ticket.reason && <p className="text-sm text-muted">{ticket.reason}</p>}
      <NeedsYou needs={needs} dismiss={dismiss} jump={jump} follow={tickets && followOffered(ticket, tickets, choices) ? <Follow ticket={ticket} tickets={tickets} choices={choices} /> : undefined} />
      {cards?.map((c) => (
        <div key={c.review.id} data-msg={c.review.id} className="min-w-0">
          <ProposedReview review={c.review} id={c.review.id} from={c.from} posting={c.posting} dismissed={c.dismissed} />
        </div>
      ))}
      <p className="panel p-3 text-sm">
        <AppLink to={`/tickets/${encodeURIComponent(conv.id)}?read`}>Read the ticket</AppLink>
      </p>
      {timeline.error && (
        <Notice kind={timeline.error.available ? "refused" : "blocked"} title={`${timeline.error.tool ?? "timeline"} is ${timeline.error.available ? "failing" : "down"}`}>
          {timeline.error.message}. The rest of the page keeps working.
        </Notice>
      )}
      {timeline.loading && !timeline.data && <p className="text-muted">Loading…</p>}
      {events && <Timeline events={events} pullRequest={ticket.pull_request} finished={isFinished(ticket)} truncated={timeline.data?.truncated} />}
      {tickets && lead && <LeadDrafts drafts={leadProposed(tickets, ticket)} messages={messages} rooms={rooms} />}
      {tickets && lead && (ticket.follows?.length ?? 0) > 0 && <LeadFollows ticket={ticket} tickets={tickets} />}
      {!isFinished(ticket) && !ticket.error && <TicketActions ticket={ticket} />}
    </aside>
  );
}

/** The selected conversation: the thread (messages, events and proposals in time order) with the one box the human's types allow, and, for a ticket's, its facts. */
function Pane({ conv, ticket, live, choices, slots, queue, tickets, hosts, cap, rooms }: { rooms?: Room[]; conv: Conversation; ticket?: Ticket; live: Live; choices: TicketList["choices"]; slots?: TicketList["slots"]; queue?: string[]; tickets?: Ticket[]; hosts?: number; cap?: number | null }) {
  const { msgs, all, answer, ask, room } = useConversation(conv.id, ticket, live);
  const timeline = useEvents(conv.id, live.ticks.regisseur);
  const events = Array.isArray(timeline.data?.events) ? timeline.data.events : undefined;
  // A pull-request role's ticket in review: the lead rooms that may hold a proposed review of its pull request, read by their messages (the room summary's `waiting` only says the oldest ask).
  const pr = ticket && deliversPullRequests(ticket, choices) && ticket.state === "review" ? ticket.pull_request : undefined;
  const leadRooms = useMemo(() => {
    if (!pr) return [];
    return (tickets ?? []).flatMap((l) => {
      const r = isLeadTicket(l, choices) ? roomOfTicket(rooms, l.ticket) : undefined;
      if (!r || r.closed) return [];
      const w = standing(r.waiting, tickets ?? []);
      return (!isFinished(l) && !isDraft(l)) || (w?.type === "propose-review" && w.pull_request === pr) ? [{ lead: l.ticket, room: r.name }] : [];
    });
  }, [pr, tickets, rooms, choices]);
  const fetchedLeads = useRoomsMessages(leadRooms, live.ticks.mime);
  const leads = useMemo(
    () => leadRooms.map((l) => ({ lead: l.lead, messages: mergeMessages(fetchedLeads.data?.find((x) => x.lead === l.lead)?.messages ?? [], live.mime.filter((m) => inRoom(m, l.room))) })),
    [leadRooms, fetchedLeads.data, live.mime],
  );
  const allWithLeads = useMemo(() => mergeMessages(all, leads.flatMap((l) => l.messages.filter((m) => asReview(m)?.pullRequest === pr))), [all, leads, pr]);
  const reviews = useReviewPosting(allWithLeads, tickets, live);
  const leadEvents = useEventsOf(leads.map((l) => l.lead), live.ticks.regisseur);
  // The proposals the human set aside: the record says (the ticket's events), the stream says so at once, and this page's own click.
  const [dismissedHere, setDismissedHere] = useState<ReadonlySet<string>>(new Set());
  const dismissed = useMemo(() => dismissedOf([...(events ?? []), ...(leadEvents.data ?? [])], new Set([...live.posted, ...dismissedHere])), [events, leadEvents.data, live.posted, dismissedHere]);
  const needs = needsYou(all, { ticket, dismissed, reviews, tickets, delivers: deliversPullRequests(ticket, choices), events, leads });
  const cards = needs.flatMap((n) => {
    const m = n.pane ? allWithLeads.find((x) => x.id === n.id) : undefined;
    const review = m && asReview(m);
    return m && review ? [{ review, from: whoWord(m.from), posting: postingFor(review, allWithLeads, reviews), dismissed: dismissed.has(n.id) }] : [];
  });
  const ready = needs.find((n) => n.kind === "ready");
  const proposedReviews = useMemo(() => new Map(ready && cards[0] ? [[ready.id, cards[0].review] as const] : []), [ready, cards]);
  const leadOf = new Map(needs.flatMap((n) => (n.pane ? [[n.id, n.pane.lead] as const] : [])));
  const lead = ticket && isLeadTicket(ticket, choices);
  const slot = lead && !isFinished(ticket) ? slotLine(slots, queue) : undefined;
  const live_ = !!ticket && !isFinished(ticket);
  // One box at a time: the answer box while a question is open, the note box otherwise.
  const box = boxFor(all, { answer: live_ && !!answer, note: !!ask });
  return (
    <section aria-label="Conversation" className="min-w-0 space-y-3">
      <AppLink to="/messages" className="text-sm md:hidden">
        ← Messages
      </AppLink>
      <header className="min-w-0 space-y-1">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <h2 className="min-w-0 text-xl font-semibold [overflow-wrap:anywhere]">{conv.title}</h2>
        </div>
        <ConversationFacts conv={conv} ticket={ticket} cap={cap} />
        {((conv.room && membersLine(conv.room)) || (ticket && tickets && followShown(ticket, tickets, choices))) && (
          <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm text-muted" aria-label="Who is in the room">
            {conv.room && membersLine(conv.room) && <Members room={conv.room} />}
            {ticket && tickets && <Follow ticket={ticket} tickets={tickets} choices={choices} />}
          </p>
        )}
        {lead && ticket && (
          <p className="text-sm text-muted" role="status">
            {leadLine(ticket)}
            {slot && ` · ${slot}`}
          </p>
        )}
      </header>
      <div className="grid grid-cols-[minmax(0,1fr)] items-start gap-4 xl:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
        <div className="min-w-0 space-y-3">
          {msgs.error && (
            <Notice kind={msgs.error.available ? "refused" : "blocked"} title={`${msgs.error.tool ?? "messages"} is ${msgs.error.available ? "failing" : "down"}`}>
              {msgs.error.message}. The rest of the page keeps working.
            </Notice>
          )}
          {msgs.loading && !msgs.data && <p className="text-muted">Loading…</p>}
          {msgs.data && (
            <Chat
              messages={all}
              events={ticket ? events : undefined}
              ticket={conv.id}
              reviews={reviews}
              proposals={tickets ? { tickets, rooms } : undefined}
              dismissed={dismissed}
              proposedReviews={proposedReviews}
              answer={answer}
              answerOn={box?.box === "answer" ? box.question : ""}
              className="h-[55vh] min-h-72 xl:h-[calc(100vh-22rem)]"
            />
          )}
          {msgs.data && box?.box === "note" && <AskUnder ticket={ticket} ask={ask} room={!!room} />}
        </div>
        {ticket && (
          <Facts
            ticket={ticket}
            conv={conv}
            needs={needs}
            dismiss={async (id) => {
              await write.dismiss(leadOf.get(id) ?? conv.id, id);
              setDismissedHere((s) => new Set([...s, id]));
            }}
            timeline={timeline}
            hosts={hosts}
            lead={!!lead}
            tickets={tickets}
            messages={all}
            rooms={rooms}
            choices={choices}
            cards={cards}
          />
        )}
      </div>
    </section>
  );
}

/** The Messages console: the conversations the human is in, and the one selected. At phone width they are one at a time. */
export function MessagesPage({ live, list, rooms, selected }: { live: Live; list: Loaded<TicketList>; rooms: Loaded<Room[]>; selected?: string }) {
  const tickets = list.data?.tickets ?? [];
  const choices = list.data?.choices;
  const [showClosed, setShowClosed] = useState(false);
  const [creating, setCreating] = useState(false);
  // The lead New conversation just wrote, until the list brings it.
  const [started, setStarted] = useState<string>();
  const items = conversations(rooms.data, tickets, choices, showClosed);
  const closed = closedCount(rooms.data, tickets, choices);
  const ticket = tickets.find((t) => t.ticket === selected);
  // A ticket that hasn't started (a draft, a queued ticket) is a document, in Tickets; App redirects there. One that started and has no room is still a conversation.
  const conv = selected === undefined ? undefined : items.find((c) => c.key === selected) ?? conversations(rooms.data, tickets, choices, true).find((c) => c.key === selected) ?? (ticket && pageFor(ticket, rooms.data) === "conversation" ? ticketConversation(ticket) : undefined);
  const canStart = leadRoles(choices).length > 0;
  const detail = creating || selected !== undefined;
  const check = useId();
  return (
    <section aria-labelledby="messages-h" className="space-y-4">
      <h2 id="messages-h" className="sr-only">
        Messages
      </h2>
      {(rooms.error || list.error) && !(rooms.data && list.data) && (
        <Notice kind="refused" title="Conversations can't be read">
          {(rooms.error ?? list.error)!.message}. Retrying.
        </Notice>
      )}
      <div className="grid grid-cols-[minmax(0,1fr)] items-start gap-4 md:grid-cols-[minmax(0,1fr)_minmax(0,2fr)]">
        <div className={cn("panel min-w-0", detail && "hidden md:block")}>
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line p-3">
            <h3 className="text-lg font-semibold">Messages</h3>
            {canStart && (
              <button
                type="button"
                className="btn"
                onClick={() => {
                  setCreating(true);
                  if (selected !== undefined) go("/messages");
                }}
              >
                New conversation
              </button>
            )}
          </div>
          {!rooms.data && !list.data && <p className="p-3 text-muted">Loading…</p>}
          <List items={items} selected={creating ? undefined : selected} />
          {closed > 0 && (
            <label htmlFor={check} className="flex items-center gap-2 border-t border-line p-3 text-sm">
              <input id={check} type="checkbox" checked={showClosed} onChange={(e) => setShowClosed(e.target.checked)} />
              Show closed ({closed})
            </label>
          )}
        </div>
        <div className={cn("min-w-0", !detail && "hidden md:block")}>
          {creating ? (
            <>
              <AppLink to="/messages" className="mb-3 block text-sm md:hidden" >
                ← Messages
              </AppLink>
              <NewConversation
                choices={choices}
                cancel={() => setCreating(false)}
                started={(id) => {
                  setCreating(false);
                  setStarted(id);
                  go(open(id));
                }}
              />
            </>
          ) : selected === undefined ? (
            <p className="panel p-4 text-muted">Choose a conversation.</p>
          ) : conv ? (
            <Pane key={conv.key} conv={conv} ticket={ticket} live={live} choices={choices} slots={list.data?.slots} queue={list.data?.queue} tickets={tickets} hosts={list.data?.slots?.hosts?.length} cap={list.data?.slots?.max} rooms={rooms.data} />
          ) : (
            <div className="space-y-3">
              <AppLink to="/messages" className="text-sm md:hidden">
                ← Messages
              </AppLink>
              <p role="status" className="panel p-4 text-muted">
                {started === selected || (!list.data && !rooms.data) ? "Starting the lead…" : <>No such ticket: <span className="font-mono">{selected}</span>.</>}
              </p>
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
