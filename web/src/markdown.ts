// The blocks of a little Markdown: pure, so it can be tested. markdown.tsx draws them.

export type Block =
  | { kind: "heading"; level: number; text: string }
  | { kind: "para"; text: string }
  | { kind: "code"; text: string }
  | { kind: "quote"; text: string }
  | { kind: "list"; ordered: boolean; items: string[] };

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
      const ordered = /^\s*\d+\./.test(l);
      const items: string[] = [];
      while (i < lines.length && /^\s*([-*+]|\d+\.)\s/.test(lines[i])) items.push(lines[i++].replace(/^\s*([-*+]|\d+\.)\s+/, ""));
      out.push({ kind: "list", ordered, items });
    } else {
      const p: string[] = [];
      while (i < lines.length && lines[i].trim() !== "" && (p.length === 0 || !startsBlock(lines[i]))) p.push(lines[i++]);
      out.push({ kind: "para", text: p.join("\n") });
    }
  }
  return out;
}
