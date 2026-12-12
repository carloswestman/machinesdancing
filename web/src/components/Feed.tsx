import { memo } from "react";
import type { FeedItem } from "../model.ts";
import { Scroll, MEANING, cn, time } from "./ui.tsx";

const KIND = { refused: "refused", human: "question", blocked: "blocked", fault: "fault", told: "told", plain: "quiet" } as const;

export function Feed({ items, empty, className }: { items: FeedItem[]; empty?: string; className?: string }) {
  return (
    <Scroll className={cn("panel", className)}>
      {items.length === 0 ? (
        <p className="p-3 text-sm text-muted">{empty ?? "Nothing yet. Events appear here as they happen."}</p>
      ) : (
        <ul className="divide-y divide-line/60" aria-live="off">
          {items.map((i) => (
            <FeedRow key={i.key} i={i} />
          ))}
        </ul>
      )}
    </Scroll>
  );
}

/** One row. The items never change once made, so a row is drawn once, however many arrive after it. */
const FeedRow = memo(function FeedRow({ i }: { i: FeedItem }) {
  const m = MEANING[KIND[i.kind]];
  return (
    <li className="arrive flex min-w-0 gap-2 px-3 py-1.5 text-sm">
      <span aria-hidden className={cn("w-4 shrink-0 text-center", m.text)}>
        {i.kind === "plain" ? "·" : m.glyph}
      </span>
      <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
        {i.kind !== "plain" && !(i.kind === "fault" && i.text.startsWith(m.label)) && <span className={cn("mr-1 font-semibold", m.text)}>{m.label}</span>}
        <span>{i.text}</span>
      </span>
      <span className="shrink-0 font-mono text-xs text-muted">
        {i.source} {time(i.at)}
      </span>
    </li>
  );
});
