// The conversation's thread (docs/design/conversations.md): the room's posts and the system's messages,
// with the ticket's events as lines among them in time order; who a message is from and what it is,
// in words; and which box the human gets. Pure: no DOM.

import { openQuestions, ulidTime, timelineRows, type Message, type TicketEvent, type TimelineRow } from "./model.ts";

export type ThreadItem = { kind: "message"; m: Message; time: number } | { kind: "event"; row: TimelineRow; time: number };

/** Events the system's own messages already say (the `not-ready` and `conflict` it sent, the `nothing-to-do` from the worker): the thread shows the message, not both. */
const SAID_BY_MESSAGE = new Set(["not-ready", "conflict", "nothing-to-do"]);

const timeOf = (m: Message): number | undefined => {
  const t = Date.parse(m.at ?? "");
  return Number.isNaN(t) ? ulidTime(m.id) : t;
};

/** The messages and the events as one list in the order they happened. A turn's two events are one line; an item without a time stays after the one before it. */
export function threadItems(messages: Message[], events: TicketEvent[] = [], now: number = Date.now()): ThreadItem[] {
  const items: ThreadItem[] = [];
  let last = 0;
  for (const m of messages) {
    last = timeOf(m) ?? last;
    items.push({ kind: "message", m, time: last });
  }
  last = 0;
  for (const row of timelineRows(events.filter((e) => !SAID_BY_MESSAGE.has(e.event)), now)) {
    const t = Date.parse(row.at ?? "");
    last = Number.isNaN(t) ? last : t;
    items.push({ kind: "event", row, time: last });
  }
  const order = new Map(items.map((x, i) => [x, i]));
  return items.sort((a, b) => a.time - b.time || (a.kind === b.kind ? 0 : a.kind === "message" ? -1 : 1) || order.get(a)! - order.get(b)!);
}

/** "worker", "lead", "you", "system": a sender or recipient in plain words. The VM id is for the facts. */
export function whoWord(name?: string): string {
  if (!name) return "someone";
  if (name === "human") return "you";
  if (name === "system") return "system";
  if (name.startsWith("room:")) return "the room";
  const role = name.includes(":") ? name.slice(0, name.indexOf(":")) : name;
  return /^[0-9a-f]{8}$/.test(role) ? "agent" : role;
}

const TYPE_WORDS: Record<string, string> = {
  progress: "update",
  "propose-review": "proposed review",
  "propose-ticket": "proposed ticket",
  "not-ready": "not ready",
  "ready-for-review": "ready for review",
};

/** What a message is, in words: "update", "question", "your note", "proposed review", "not ready". */
export function typeWord(m: Message): string {
  const mine = m.from === "human";
  if (m.type === "note") return mine ? "your note" : "note";
  if (m.type === "answer") return mine ? "your answer" : "answer";
  return TYPE_WORDS[m.type] ?? m.type.replace(/-/g, " ");
}

/** The recipient to name in a header: none for a post to a room (the thread is the room's), or for the human (it is reading). */
export function toWord(m: Message): string | undefined {
  if (!m.to || m.to.startsWith("room:") || m.to === "human") return undefined;
  return whoWord(m.to);
}

/** Which box the human gets: the answer box on the oldest open question when it may answer; else the note box when it may post a note; else none. One at a time. */
export function boxFor(messages: Message[], can: { answer: boolean; note: boolean }): { box: "answer"; question: string } | { box: "note" } | undefined {
  const open = openQuestions(messages);
  const q = can.answer ? messages.find((m) => open.has(m.id)) : undefined;
  if (q) return { box: "answer", question: q.id };
  return can.note ? { box: "note" } : undefined;
}
