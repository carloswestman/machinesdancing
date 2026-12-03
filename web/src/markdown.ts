// The blocks of a little Markdown: pure, so it can be tested. markdown.tsx draws them.

export type Block =
  | { kind: "heading"; level: number; text: string }
  | { kind: "para"; text: string }
  | { kind: "code"; text: string }
  | { kind: "quote"; text: string }
  | List;

/** A list: each item's text (its wrapped lines joined by newlines) and the list nested under it. `start` is the first number of an ordered list. */
export type List = { kind: "list"; ordered: boolean; start: number; items: { text: string; sub?: List }[] };

const MARKER = /^(\s*)([-*+]|(\d+)\.)\s+(.*)$/;
const indentOf = (l: string) => /^\s*/.exec(l)![0].length;

/** The list whose first item is at line `i`, and the line after it. */
function list(lines: string[], i: number): [List, number] {
  const first = MARKER.exec(lines[i])!;
  const base = first[1].length;
  const out: List = { kind: "list", ordered: first[3] !== undefined, start: first[3] !== undefined ? Number(first[3]) : 1, items: [] };
  while (i < lines.length) {
    const m = MARKER.exec(lines[i]);
    if (!m || m[1].length !== base) break;
    const item: { text: string; sub?: List } = { text: m[4] };
    i++;
    while (i < lines.length) {
      let j = i;
      while (j < lines.length && lines[j].trim() === "") j++;
      if (j >= lines.length) break;
      const l = lines[j];
      const n = indentOf(l);
      if (j > i && n <= base) break; // a blank line, then something not under this item
      const mm = MARKER.exec(l);
      if (mm && n > base) {
        const [sub, k] = list(lines, j);
        item.sub = sub;
        i = k;
      } else if (mm || /^(#{1,6}\s|```|>)/.test(l.trimStart()) && n <= base) break;
      else if (item.sub) break;
      else {
        item.text += "\n" + l.trim();
        i = j + 1;
      }
    }
    out.items.push(item);
    // The next item may follow a blank line.
    let j = i;
    while (j < lines.length && lines[j].trim() === "") j++;
    if (j < lines.length) {
      const nm = MARKER.exec(lines[j]);
      if (nm && nm[1].length === base) i = j;
    }
  }
  return [out, i];
}

export function blocks(src: string): Block[] {
  const lines = src.replace(/\r\n?/g, "\n").split("\n");
  const out: Block[] = [];
  let i = 0;
  const startsBlock = (l: string) => /^(#{1,6}\s|```|>\s?|\s*([-*+]|\d+\.)\s)/.test(l);
  while (i < lines.length) {
    const l = lines[i];
    if (l.trim() === "") {
      i++;
    } else if (l.startsWith("```")) {
      const code: string[] = [];
      i++;
      while (i < lines.length && !lines[i].startsWith("```")) code.push(lines[i++]);
      i++;
      out.push({ kind: "code", text: code.join("\n") });
    } else if (/^#{1,6}\s/.test(l)) {
      const m = /^(#{1,6})\s+(.*)$/.exec(l)!;
      out.push({ kind: "heading", level: m[1].length, text: m[2].trim() });
      i++;
    } else if (/^>\s?/.test(l)) {
      const q: string[] = [];
      while (i < lines.length && /^>\s?/.test(lines[i])) q.push(lines[i++].replace(/^>\s?/, ""));
      out.push({ kind: "quote", text: q.join("\n") });
    } else if (/^\s*([-*+]|\d+\.)\s/.test(l)) {
      const [l2, k] = list(lines, i);
      out.push(l2);
      i = k;
    } else {
      const p: string[] = [];
      while (i < lines.length && lines[i].trim() !== "" && (p.length === 0 || !startsBlock(lines[i]))) p.push(lines[i++]);
      out.push({ kind: "para", text: p.join("\n") });
    }
  }
  return out;
}
