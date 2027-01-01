// Rooms in the web app (docs/design/rooms.md): what `GET /api/rooms` says, which room a ticket has,
// what the human may post in it, and the ticket's conversation made of the room's posts and the
// system's direct messages. Pure: no DOM.

import { isDraft, isFinished, mergeMessages, waitOf, type Agent, type Message, type Ticket, type TicketList } from "./model.ts";
import { isLeadTicket } from "./lead.ts";

/** What a member may do in a room, as mime says it. */
export interface Rights {
  post?: string[];
  read?: boolean;
  wake?: string[];
}

/** What a room waits on the human for: its oldest open ask. */
export interface RoomWait {
  message: string;
  type: string;
  from?: string;
  /** For a proposed review: the pull request it reviews. */
  pull_request?: string;
}

export interface Room {
  name: string;
  members?: Record<string, Rights>;
  /** The human's own rights, if it is a member. */
  human?: Rights | null;
  closed?: boolean;
  /** When the last accepted post was made (RFC 3339). */
  last?: string | null;
  waiting?: RoomWait | null;
}

/** The name of a ticket's room. */
export const ticketRoom = (ticket: string): string => `ticket:${ticket}`;

/** A ticket's room, if mime has one. */
export function roomOfTicket(rooms: Room[] | undefined, ticket: string): Room | undefined {
  return rooms?.find((r) => r.name === ticketRoom(ticket));
}

/** The types the human may post in a room: none once it is closed or the human isn't in it. */
export function humanTypes(room: Room | undefined): string[] {
  return room && !room.closed ? [...(room.human?.post ?? [])] : [];
}

/** Whether the human may post `type` in the room. */
export const canPost = (room: Room | undefined, type: string): boolean => humanTypes(room).includes(type);

/** Whether a message is a post to this room. */
export const inRoom = (m: Message, room: Room | string): boolean => m.to === `room:${typeof room === "string" ? room : room.name}`;

/**
 * A ticket's conversation once its room exists: the room's posts, and the system's direct messages
 * (task, review, conflict, not-ready, progress) and its agents' `propose-ticket` and `ready-for-review` from the ticket's own record, in time order. The other direct
 * messages are the room's now.
 */
export function roomConversation(posts: Message[], direct: Message[]): Message[] {
  return mergeMessages(
    posts,
    // A proposal is sent to the system, not the room: the ticket's own agent's stays, for its buttons.
    direct.filter((m) => (m.from === "system" || ((m.type === "propose-ticket" || m.type === "ready-for-review") && m.to === "system")) && !m.to?.startsWith("room:")),
  );
}

/** The agent a room's wait is on: the one that posted the ask, else the ticket's first. */
function waiter(t: Ticket, w: RoomWait): Agent | undefined {
  const agents = t.agents ?? [];
  return agents.find((a) => `${a.role}:${a.vm}` === w.from) ?? agents[0];
}

/**
 * A room's wait, unless it is a proposed review that has been acted on: the ticket whose pull request it
 * reviews is no longer in `review` (done, cancelled, or back in flight), or isn't in the list. The server
 * has applied the same rule (and the other two: the human posted after it, a newer ready-for-review came)
 * to the record when it summed the room up; this keeps the page right between its polls. Mirrors
 * `review_stands` in crates/webapp/src/api.rs. A review regisseur posted for it, or a proposal the human dismissed (`posted`: the proposals' ids, from the stream), ends it too.
 */
export function standing(w: RoomWait | null | undefined, list: Ticket[], posted?: ReadonlySet<string>): RoomWait | undefined {
  if (!w) return undefined;
  if (posted?.has(w.message)) return undefined;
  if (w.type !== "propose-review") return w;
  if (!w.pull_request) return w;
  return list.some((t) => t.pull_request === w.pull_request && t.state === "review") ? w : undefined;
}

/**
 * The tickets with what their rooms wait for set on the agent, as regisseur's `waiting_for_human`
 * will say it (R2, part 2): so the waiting markers, the counts and "Waiting for you" see a question in a
 * room as they see a direct one. An agent that already waits keeps its own.
 */
export function withRoomWaits(list: Ticket[], rooms: Room[] | undefined, posted?: ReadonlySet<string>): Ticket[] {
  if (!rooms?.some((r) => r.waiting)) return list;
  let changed = false;
  const out = list.map((t) => {
    const w = standing(roomOfTicket(rooms, t.ticket)?.waiting, list, posted);
    const a = w && t.agents?.length ? waiter(t, w) : undefined;
    if (!w || !a || waitOf(a)) return t;
    const waiting_for_human = { message: w.message, type: w.type === "propose-review" ? "ready-for-review" : "question" };
    changed = true;
    return { ...t, agents: t.agents!.map((x) => (x === a ? { ...x, waiting_for_human } : x)) };
  });
  return changed ? out : list;
}

/** One entry of the Messages console's list: a room the human is in, or a lead ticket's direct conversation. */
export interface Conversation {
  /** What the address names: the ticket's id. */
  key: string;
  title: string;
  id: string;
  role?: string;
  ticket?: Ticket;
  /** None for a direct conversation (an instance without templates). */
  room?: Room;
  /** When it last moved (RFC 3339), if known: a room's last post; for a direct conversation, only when its ticket finished or its agent parked. */
  last?: string;
  /** An open question or proposal waits on the human. */
  waiting: boolean;
  /** For what, in words: "question", "review to post", "review". */
  waitFor?: string;
  /** A closed room, or a finished ticket's direct conversation. */
  closed: boolean;
}

const TICKET_ROOM = "ticket:";

/** What a conversation waits on the human for, in words: its room's oldest ask, else what its agents wait on. */
export function waitFor(room: Room | undefined, ticket: Ticket | undefined): string | undefined {
  const w = room?.waiting;
  if (w) return w.type === "propose-review" ? "review to post" : "question";
  const kinds = (ticket?.agents ?? []).map(waitOf);
  if (kinds.some((k) => k?.kind === "question")) return "question";
  return kinds.some((k) => k?.kind === "review") ? "review" : undefined;
}

/** The key of a room's conversation in the address. */
export const conversationKey = (room: Room): string => room.name.slice(TICKET_ROOM.length);

const moved = (t: Ticket | undefined): string | undefined => t?.finished ?? t?.agents?.find((a) => a.parked_since)?.parked_since ?? undefined;

/**
 * The console's list: every room the human is in, and, for a lead ticket that has no room, its
 * direct conversation. Waiting first, then the most recent. Closed rooms of finished tickets (and
 * finished leads' direct conversations) are left out unless `showClosed`.
 */
export function conversations(rooms: Room[] | undefined, tickets: Ticket[], choices?: TicketList["choices"], showClosed = false): Conversation[] {
  const byId = new Map(tickets.map((t) => [t.ticket, t]));
  const out: Conversation[] = [];
  const taken = new Set<string>();
  for (const room of rooms ?? []) {
    // Only ticket rooms exist yet (rooms.md, open question 3).
    if (!room.human || !room.name.startsWith(TICKET_ROOM)) continue;
    const key = conversationKey(room);
    const ticket = byId.get(key);
    taken.add(key);
    const closed = !!room.closed;
    if (closed && !showClosed && (!ticket || isFinished(ticket))) continue;
    out.push({
      key,
      id: key,
      title: ticket?.title || key,
      role: ticket?.role ?? undefined,
      ticket,
      room,
      last: room.last ?? undefined,
      waiting: !closed && (!!room.waiting || !!ticket?.agents?.some((a) => waitOf(a))),
      waitFor: closed ? undefined : waitFor(room, ticket),
      closed,
    });
  }
  for (const t of tickets) {
    if (taken.has(t.ticket) || !isLeadTicket(t, choices) || isDraft(t)) continue;
    const closed = isFinished(t);
    if (closed && !showClosed) continue;
    out.push({ key: t.ticket, id: t.ticket, title: t.title || t.ticket, role: t.role ?? undefined, ticket: t, last: moved(t), waiting: !closed && !!t.agents?.some((a) => waitOf(a)), waitFor: closed ? undefined : waitFor(undefined, t), closed });
  }
  return out.sort((a, b) => Number(b.waiting) - Number(a.waiting) || (b.last ?? "").localeCompare(a.last ?? "") || b.key.localeCompare(a.key));
}

/** How many closed conversations `conversations` leaves out, for the control that shows them. */
export function closedCount(rooms: Room[] | undefined, tickets: Ticket[], choices?: TicketList["choices"]): number {
  return conversations(rooms, tickets, choices, true).length - conversations(rooms, tickets, choices, false).length;
}

/** A ticket's conversation when it has no room and isn't a lead's: what the address opens for a draft or a queued ticket. */
export function ticketConversation(t: Ticket): Conversation {
  const closed = isFinished(t);
  return { key: t.ticket, id: t.ticket, title: t.title || t.ticket, role: t.role ?? undefined, ticket: t, last: moved(t), waiting: false, closed };
}

/**
 * The room's members in words, one line: "worker · you · lead (reads)". The agent's role (the name's part before
 * `:`), "you" for the human, "(reads)" for a member that can't post. Undefined with no members.
 */
export function membersLine(room: Room): string | undefined {
  const words = members(room).map((m) => (m.reads ? `${m.who} (reads)` : m.who));
  return words.length > 0 ? words.join(" · ") : undefined;
}

/** The room's members, each as the word for it, whether it only reads, and its role (none for the human). */
export function members(room: Room): { who: string; role?: string; reads: boolean }[] {
  return Object.entries(room.members ?? {}).map(([name, rights]) => {
    const human = name === "human";
    const who = human ? "you" : name.split(":")[0];
    return { who, role: human || who === "system" ? undefined : who, reads: !(rights.post && rights.post.length > 0) };
  });
}
