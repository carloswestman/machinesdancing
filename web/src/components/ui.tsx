import { createContext, memo, useContext, forwardRef, useLayoutEffect, useRef, type ReactNode, type Ref } from "react";
import * as ScrollArea from "@radix-ui/react-scroll-area";
import { fullTime, momentParts, safeUrl, type Attention } from "../model.ts";

export function cn(...parts: (string | false | null | undefined)[]): string {
  return parts.filter(Boolean).join(" ");
}

/** What each accent means, with a glyph and a word: colour is never the only signal. */
export const MEANING: Record<Attention | "refused" | "cant-wake" | "allowed" | "fault" | "told", { glyph: string; label: string; text: string; glow: string }> = {
  question: { glyph: "?", label: "question waiting", text: "text-human", glow: "var(--c-human)" },
  review: { glyph: "?", label: "review", text: "text-human", glow: "var(--c-human)" },
  blocked: { glyph: "■", label: "blocked", text: "text-blocked", glow: "var(--c-blocked)" },
  "cant-wake": { glyph: "◌", label: "can't wake", text: "text-blocked", glow: "var(--c-blocked)" },
  refused: { glyph: "✕", label: "refused", text: "text-refused", glow: "var(--c-refused)" },
  active: { glyph: "●", label: "active", text: "text-active", glow: "var(--c-active)" },
  allowed: { glyph: "✓", label: "ok", text: "text-allowed", glow: "var(--c-allowed)" },
  fault: { glyph: "!", label: "error", text: "text-muted", glow: "transparent" },
  told: { glyph: "›", label: "told", text: "text-muted", glow: "transparent" },
  quiet: { glyph: "○", label: "quiet", text: "text-muted", glow: "transparent" },
};

export function Badge({ kind, children }: { kind: keyof typeof MEANING; children?: ReactNode }) {
  const m = MEANING[kind];
  return (
    <span className={cn("chip", m.text)}>
      <span aria-hidden className={cn(kind === "active" && "pulse")}>
        {m.glyph}
      </span>
      <span>{children ?? m.label}</span>
    </span>
  );
}

/** A link only if it's https; otherwise the text, as text. */
export function Link({ href, children }: { href: unknown; children?: ReactNode }) {
  const url = safeUrl(href);
  if (!url) return <span className="break-all">{children ?? String(href)}</span>;
  return (
    <a href={url} target="_blank" rel="noopener noreferrer">
      {children ?? url}
    </a>
  );
}

/** A scrolling box. `max` is for one as tall as its content up to a cap (a class such as `max-h-[28rem]`), instead of the height its `className` gives. */
export function Scroll({ children, className, max, viewport }: { children: ReactNode; className?: string; max?: string; /** The scrolling box itself, for a caller that needs to move or read it. */ viewport?: Ref<HTMLDivElement> }) {
  return (
    <ScrollArea.Root className={cn("overflow-hidden", className)}>
      <ScrollArea.Viewport ref={viewport} className={cn(max ?? "h-full", "w-full [&>div]:!block")}>{children}</ScrollArea.Viewport>
      <ScrollArea.Scrollbar orientation="vertical" className="flex w-2 touch-none select-none p-0.5">
        <ScrollArea.Thumb className="relative flex-1 rounded-full bg-line" />
      </ScrollArea.Scrollbar>
    </ScrollArea.Root>
  );
}

export function Notice({ kind, title, children }: { kind: "blocked" | "refused"; title: string; children?: ReactNode }) {
  const m = MEANING[kind];
  return (
    <div role="status" className={cn("panel glow p-3 text-sm")} style={{ ["--glow" as string]: m.glow }}>
      <p className={cn("font-semibold", m.text)}>
        <span aria-hidden>{m.glyph}</span> {title}
      </p>
      {children && <p className="mt-1 text-muted">{children}</p>}
    </div>
  );
}

/** The moment watched, renewed at most every 30 s (the page's clock, or the past's). Absent: the wall clock. */
export const WatchedNow = createContext<number | undefined>(undefined);

/** One moment: "just now", "N min ago", "14:03" or "Dec 23, 14:03", with the full time (UTC) as its title. `utc` adds " UTC" to a clock time. */
export const Moment = memo(function Moment({ at, now, utc, className }: { at?: string | number; now?: number; utc?: boolean; className?: string }) {
  const ctx = useContext(WatchedNow);
  if (at === undefined || at === "" || at === 0) return null;
  const p = momentParts(at, now ?? ctx ?? Date.now());
  if (!p.text) return null;
  const t = typeof at === "number" ? new Date(at).toISOString() : at;
  return (
    <time dateTime={t} title={fullTime(at)} className={className}>
      {p.text}
      {utc && p.clock ? " UTC" : ""}
    </time>
  );
});

/** A textarea that is as tall as its text, so the page scrolls and the box doesn't. */
export const GrowingText = forwardRef<HTMLTextAreaElement, React.TextareaHTMLAttributes<HTMLTextAreaElement>>(function GrowingText(props, outer) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const fit = () => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    if (el.scrollHeight) el.style.height = `${el.scrollHeight + el.offsetHeight - el.clientHeight}px`; // the border is outside scrollHeight
  };
  useLayoutEffect(() => {
    fit();
    window.addEventListener("resize", fit);
    return () => window.removeEventListener("resize", fit);
  });
  return (
    <textarea
      ref={(el) => {
        ref.current = el;
        if (typeof outer === "function") outer(el);
        else if (outer) outer.current = el;
      }}
      {...props}
    />
  );
});

