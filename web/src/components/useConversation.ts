import { useCallback, useMemo, useState } from "react";
import { useMessages, useRoomMessages, useRooms, type Live } from "../hooks.ts";
import { askable, endpoints, mergeMessages, related, type Message, type Ticket } from "../model.ts";
import { canPost, inRoom, roomConversation, roomOfTicket } from "../rooms.ts";
import * as write from "../write.ts";

/**
 * A ticket's conversation: the record, what arrived on the stream, and what this page just sent (shown at once as the human's; the record's own line replaces it). Also the two ways to speak in it.
 * Once the ticket has a room, the conversation is the room's posts and the system's direct messages to its agents, and the two ways to speak post to the room: `answer` and `ask` are undefined where the human may not post that type there.
 */
export function useConversation(id: string, ticket: Ticket | undefined, live: Live) {
  const msgs = useMessages(id, live.ticks.mime);
  const rooms = useRooms(live.ticks.mime);
  const room = roomOfTicket(rooms.data, id);
  const posts = useRoomMessages(room?.name, live.ticks.mime);
  const [sent, setSent] = useState<Message[]>([]);
  const answer = useCallback(
    async (q: Message, text: string) => {
      if (room) {
        const r = await write.roomPost(room.name, { type: "answer", text, re: q.id });
        setSent((s) => [...s, { id: r.id, at: new Date().toISOString(), from: "human", to: `room:${room.name}`, type: "answer", re: q.id, body: { text } }]);
        return;
      }
      const r = await write.answer(id, q.id, text);
      setSent((s) => [...s, { id: r.id, at: new Date().toISOString(), from: "human", to: q.from, type: "answer", refs: [q.id], body: { text } }]);
    },
    [id, room],
  );
  const ask = useCallback(
    async (text: string, to?: string) => {
      if (room) {
        const r = await write.roomPost(room.name, { type: "note", text });
        setSent((s) => [...s, { id: r.id, at: new Date().toISOString(), from: "human", to: `room:${room.name}`, type: "note", body: { text } }]);
        return;
      }
      const r = await write.note(id, text, to);
      const target = to ?? (ticket ? askable(ticket)[0] : undefined);
      setSent((s) => [...s, { id: r.id, at: new Date().toISOString(), from: "human", to: target, type: "note", body: { text } }]);
    },
    [id, ticket, room],
  );
  const all = useMemo<Message[]>(() => {
    const fetched = mergeMessages(msgs.data ?? [], room ? sent.filter((m) => !inRoom(m, room)) : sent);
    const ends = ticket ? endpoints(ticket, fetched, live.mime) : new Set<string>();
    const streamed = ticket ? live.mime.filter((m) => related(m, ticket, ends)) : [];
    const direct = mergeMessages(fetched, streamed);
    if (!room) return direct;
    const inThis = (m: Message) => inRoom(m, room);
    return roomConversation(mergeMessages(mergeMessages(posts.data ?? [], sent.filter(inThis)), live.mime.filter(inThis)), direct);
  }, [msgs.data, sent, live.mime, ticket, room, posts.data]);
  return {
    msgs,
    all,
    room,
    /** What the human may say: undefined for a type the room doesn't let it post. */
    answer: room && !canPost(room, "answer") ? undefined : answer,
    ask: room && !canPost(room, "note") ? undefined : ask,
    rooms: rooms.data,
  };
}
