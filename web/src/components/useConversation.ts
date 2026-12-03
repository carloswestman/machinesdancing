import { useCallback, useMemo, useState } from "react";
import { useMessages, type Live } from "../hooks.ts";
import { askable, endpoints, mergeMessages, related, type Message, type Ticket } from "../model.ts";
import * as write from "../write.ts";

/** A ticket's conversation: the record, what arrived on the stream, and what this page just sent (shown at once as the human's; the record's own line replaces it). Also the two ways to speak in it. */
export function useConversation(id: string, ticket: Ticket | undefined, live: Live) {
  const msgs = useMessages(id, live.ticks.mime);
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
    const streamed = ticket ? live.mime.filter((m) => related(m, ticket, ends)) : [];
    return mergeMessages(fetched, streamed);
  }, [msgs.data, sent, live.mime, ticket]);
  return { msgs, all, answer, ask };
}
