import { useEffect, useRef } from "react";
import { bodyText, isRefused, openQuestions, type Message } from "../model.ts";
import { Link, Scroll, MEANING, cn, time } from "./ui.tsx";

function who(from: string): { name: string; side: "left" | "right" } {
  return { name: from, side: from === "human" ? "right" : "left" };
}

export function Bubble({ m, open }: { m: Message; open: boolean }) {
  const { name, side } = who(m.from);
  const refused = isRefused(m);
  const glow = refused ? MEANING.refused.glow : open ? MEANING.question.glow : "transparent";
  return (
    <li className={cn("arrive flex", side === "right" ? "justify-end" : "justify-start")}>
      <article
        className={cn("glow max-w-[min(42rem,92%)] rounded-lg border border-line px-3 py-2", side === "right" ? "bg-raised" : "bg-panel")}
        style={{ ["--glow" as string]: glow }}
      >
        <header className="flex flex-wrap items-baseline gap-x-2 text-xs text-muted">
          <span className="font-mono font-semibold text-fg">{name}</span>
          <span aria-hidden>→</span>
          <span className="sr-only">to</span>
          <span className="font-mono">{m.to ?? "?"}</span>
          <span className="chip !py-0">{m.type}</span>
          {open && (
            <span className={cn("font-semibold", MEANING.question.text)}>
              <span aria-hidden>? </span>waiting for an answer
            </span>
          )}
          {refused && (
            <span className={cn("font-semibold", MEANING.refused.text)}>
              <span aria-hidden>✕ </span>{`refused${m.reason ? `: ${m.reason}` : ""}`}
            </span>
          )}
          <span className="ml-auto font-mono">{time(m.at)}</span>
        </header>
        {/* Agent text, as text: no markup, no style. */}
        <p className="mt-1 whitespace-pre-wrap break-words text-sm">{bodyText(m)}</p>
        {m.refs && m.refs.length > 0 && (
          <ul className="mt-2 flex flex-wrap gap-x-3 gap-y-1 text-xs">
            {m.refs.map((r) => (
              <li key={r} className="min-w-0">
                <span className="text-muted">ref </span>
                <Link href={r}>{r}</Link>
              </li>
            ))}
          </ul>
        )}
      </article>
    </li>
  );
}

export function Chat({ messages }: { messages: Message[] }) {
  const open = openQuestions(messages);
  const end = useRef<HTMLLIElement>(null);
  const n = messages.length;
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [n]);
  if (n === 0) return <p className="p-4 text-sm text-muted">No messages for this ticket yet.</p>;
  return (
    <Scroll className="h-[60vh] min-h-72">
      <ol className="space-y-3 p-3" aria-label="Conversation">
        {messages.map((m) => (
          <Bubble key={m.id} m={m} open={open.has(m.id)} />
        ))}
        <li ref={end} aria-hidden />
      </ol>
    </Scroll>
  );
}
