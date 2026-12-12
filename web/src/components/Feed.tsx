import { memo } from "react";
import type { FeedItem } from "../model.ts";
import { Link, Scroll, MEANING, cn, time } from "./ui.tsx";

const KIND = { refused: "refused", human: "question", blocked: "blocked", fault: "fault", told: "told", plain: "quiet" } as const;

/** The feed. With `onPick`, a row with a time is a button that moves the time bar to that moment. */
export function Feed({ items, empty, className, onPick }: { items: FeedItem[]; empty?: string; className?: string; onPick?: (at: number) => void }) {
  return (
    <Scroll className={cn("panel", className)}>
      {items.length === 0 ? (
        <p className="p-3 text-sm text-muted">{empty ?? "Nothing yet. Events appear here as they happen."}</p>
      ) : (
        <ul className="divide-y divide-line/60" aria-live="off">
          {items.map((i) => (
            <FeedRow key={i.key} i={i} onPick={onPick} />
          ))}
        </ul>
      )}
    </Scroll>
  );
}

/** One row. The items never change once made, so a row is drawn once, however many arrive after it. */
const FeedRow = memo(function FeedRow({ i, onPick }: { i: FeedItem; onPick?: (at: number) => void }) {
  const m = MEANING[KIND[i.kind]];
  const ms = i.at ? Date.parse(i.at) : NaN;
  const pick = onPick && !Number.isNaN(ms) ? () => onPick(ms) : undefined;
  const stamp = (
    <span className="shrink-0 font-mono text-xs text-muted">
      {i.source} {time(i.at)}
    </span>
  );
  const body = (
    <>
      <span aria-hidden className={cn("w-4 shrink-0 text-center", m.text)}>
        {i.kind === "plain" ? "·" : m.glyph}
      </span>
      <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
        {i.kind !== "plain" && !(i.kind === "fault" && i.text.startsWith(m.label)) && <span className={cn("mr-1 font-semibold", m.text)}>{m.label}</span>}
        {i.url ? <Link href={i.url}>{i.text}</Link> : <span>{i.text}</span>}
      </span>
      {!i.url && stamp}
    </>
  );
  return (
    <li className="arrive min-w-0">
      {i.url ? (
        // A link can't sit inside a button: the time is the button that seeks.
        <div className="flex min-w-0 gap-2 px-3 py-1.5 text-sm">
          {body}
          {pick ? (
            <button type="button" onClick={pick} className="shrink-0 rounded font-mono text-xs text-muted hover:bg-line/40">
              {i.source} {time(i.at)}
            </button>
          ) : (
            stamp
          )}
        </div>
      ) : pick ? (
        <button type="button" onClick={pick} className="flex w-full min-w-0 gap-2 px-3 py-1.5 text-left text-sm hover:bg-line/40">
          {body}
        </button>
      ) : (
        <div className="flex min-w-0 gap-2 px-3 py-1.5 text-sm">{body}</div>
      )}
    </li>
  );
});
