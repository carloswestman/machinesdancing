import { cn } from "./components/ui.tsx";
// A small Markdown reader for the form's preview: headings, paragraphs, lists, quotes, code, bold,
// italic, code spans, and links (https only). It builds React elements, never HTML, so nothing written
// in a ticket runs in the page.

import type { ReactNode } from "react";
import { blocks, type List } from "./markdown.ts";
import { safeUrl } from "./model.ts";

const INLINE = /(`[^`]+`)|(\*\*[^*]+\*\*)|(\*[^*\s][^*]*\*)|(\[[^\]]+\]\((?:[^()\s]|\([^()\s]*\))+\))/;

export function inline(s: string, key = "i"): ReactNode[] {
  const out: ReactNode[] = [];
  let rest = s;
  let n = 0;
  while (rest) {
    const m = INLINE.exec(rest);
    if (!m) {
      out.push(rest);
      break;
    }
    if (m.index > 0) out.push(rest.slice(0, m.index));
    const tok = m[0];
    const k = `${key}${n++}`;
    if (m[1]) out.push(<code key={k} className="font-mono text-[0.9em]">{tok.slice(1, -1)}</code>);
    else if (m[2]) out.push(<strong key={k}>{inline(tok.slice(2, -2), k)}</strong>);
    else if (m[3]) out.push(<em key={k}>{inline(tok.slice(1, -1), k)}</em>);
    else {
      const [, label, url] = /^\[([^\]]+)\]\(((?:[^()\s]|\([^()\s]*\))+)\)$/.exec(tok)!;
      const href = safeUrl(url);
      out.push(href ? <a key={k} href={href} target="_blank" rel="noreferrer noopener">{label}</a> : label);
    }
    rest = rest.slice(m.index + tok.length);
  }
  return out;
}

function ListView({ list }: { list: List }) {
  const L = list.ordered ? "ol" : "ul";
  return (
    <L start={list.ordered ? list.start : undefined}>
      {list.items.map((it, j) => (
        <li key={j}>
          {inline(it.text)}
          {it.sub && <ListView list={it.sub} />}
        </li>
      ))}
    </L>
  );
}

/** `#` and `##` are h2 (the page has its own h1), `###` h3, deeper ones h4. */
function heading(level: number, key: number, children: ReactNode) {
  const H = level <= 2 ? "h2" : level === 3 ? "h3" : "h4";
  return <H key={key}>{children}</H>;
}

export function Markdown({ text, className }: { text: string; className?: string }) {
  const bs = blocks(text);
  if (bs.length === 0) return <p className="text-sm text-muted">Nothing to preview yet.</p>;
  return (
    <div className={cn("prose prose-invert [overflow-wrap:anywhere]", className)}>
      {bs.map((b, i) => {
        switch (b.kind) {
          case "heading":
            return heading(b.level, i, inline(b.text));
          case "code":
            return <pre key={i} className="overflow-x-auto font-mono">{b.text}</pre>;
          case "quote":
            return <blockquote key={i}>{inline(b.text)}</blockquote>;
          case "list":
            return <ListView key={i} list={b} />;
          default:
            return <p key={i}>{inline(b.text)}</p>;
        }
      })}
    </div>
  );
}
