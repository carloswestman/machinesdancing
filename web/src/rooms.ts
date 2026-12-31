// Rooms in the web app (docs/design/rooms.md): what `GET /api/rooms` says, which room a ticket has,
// what the human may post in it, and the ticket's conversation made of the room's posts and the
// system's direct messages. Pure: no DOM.

import { mergeMessages, waitOf, type Agent, type Message, type Ticket } from "./model.ts";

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
 * (task, review, conflict, not-ready, progress) from the ticket's own record, in time order. The other direct
 * messages are the room's now.
 */
export function roomConversation(posts: Message[], direct: Message[]): Message[] {
  return mergeMessages(
    posts,
    direct.filter((m) => m.from === "system" && !m.to?.startsWith("room:")),
  );
}

/** The agent a room's wait is on: the one that posted the ask, else the ticket's first. */
function waiter(t: Ticket, w: RoomWait): Agent | undefined {
  const agents = t.agents ?? [];
  return agents.find((a) => `${a.role}:${a.vm}` === w.from) ?? agents[0];
}

/**
 * The tickets with what their rooms wait for set on the agent, as regisseur's `waiting_for_human`
 * will say it (R2, part 2): so the waiting markers, the counts and "Waiting for you" see a question in a
 * room as they see a direct one. An agent that already waits keeps its own.
 */
export function withRoomWaits(list: Ticket[], rooms: Room[] | undefined): Ticket[] {
  if (!rooms?.some((r) => r.waiting)) return list;
  let changed = false;
  const out = list.map((t) => {
    const w = roomOfTicket(rooms, t.ticket)?.waiting;
    const a = w && t.agents?.length ? waiter(t, w) : undefined;
    if (!w || !a || waitOf(a)) return t;
    const waiting_for_human = { message: w.message, type: w.type === "propose-review" ? "ready-for-review" : "question" };
    changed = true;
    return { ...t, agents: t.agents!.map((x) => (x === a ? { ...x, waiting_for_human } : x)) };
  });
  return changed ? out : list;
}
