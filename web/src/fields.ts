import { prLabel } from "./metrics.ts";

/** A type's JSON Schema, as far as the page reads it. */
export type Schema = { "x-headline"?: string; properties?: Record<string, FieldSchema> };
export type FieldSchema = { "x-hide"?: boolean; enum?: unknown[] };
export type Schemas = Record<string, Schema>;

/** A value, by what it is. */
export type Value =
  | { kind: "text"; text: string }
  | { kind: "link"; href: string; text: string }
  | { kind: "mono"; text: string }
  | { kind: "long"; text: string }
  | { kind: "list"; items: string[] };

export type Row = { label: string; value: Value };
export type Read = { headline?: Value; /** Whether the headline is short enough to be bold: one line. */ bold?: boolean; rows: Row[] };

const HEADLINE_MAX = 120;

const PULL = /^https:\/\/github\.com\/[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+\/pull\/\d+$/;
const FOLD_LINES = 6;
const FOLD_CHARS = 480;

/** Whether a string is long enough to be folded: more than about 6 lines. */
export function isLong(s: string): boolean {
  return s.split("\n").length > FOLD_LINES || s.length > FOLD_CHARS;
}

/** A value formatted by what it is: never by the name of the type or the field. */
export function format(v: unknown, field?: FieldSchema): Value | undefined {
  if (v === undefined || v === null) return undefined;
  if (Array.isArray(v)) {
    const items = v.map((x) => (typeof x === "string" ? x : JSON.stringify(x)));
    return items.length ? { kind: "list", items } : undefined;
  }
  if (typeof v === "string") {
    if (v === "") return undefined;
    if (/^[0-9a-f]{40}$/.test(v)) return { kind: "mono", text: v.slice(0, 7) };
    if (/^https?:\/\/\S+$/.test(v)) {
      const pr = /^(https:\/\/github\.com\/[^/]+\/[^/]+\/pull\/\d+)(?:[/?#].*)?$/.exec(v);
      return { kind: "link", href: v, text: pr ? prLabel(v) : v };
    }
    if (PULL.test(v)) return { kind: "link", href: v, text: prLabel(v) };
    if (field?.enum && /^[a-z0-9]+(_[a-z0-9]+)+$/.test(v)) return { kind: "text", text: v.replace(/_/g, " ") };
    return isLong(v) ? { kind: "long", text: v } : { kind: "text", text: v };
  }
  return { kind: "text", text: JSON.stringify(v) };
}

/** A message body read through its type's schema: the headline, then the other fields as label and value. Undefined when there is no schema or the body isn't an object: the caller falls back. */
export function read(body: unknown, schema: Schema | undefined): Read | undefined {
  if (!schema || typeof schema !== "object" || !body || typeof body !== "object" || Array.isArray(body)) return undefined;
  const o = body as Record<string, unknown>;
  const props = schema.properties ?? {};
  const head = typeof schema["x-headline"] === "string" ? schema["x-headline"] : undefined;
  const headline = head !== undefined ? format(o[head], props[head]) : undefined;
  const names = [...Object.keys(props), ...Object.keys(o).filter((k) => !(k in props))];
  const rows: Row[] = [];
  for (const name of names) {
    if (name === head && headline) continue;
    if (props[name]?.["x-hide"] === true) continue;
    const value = format(o[name], props[name]);
    if (value) rows.push({ label: name.replace(/_/g, " "), value });
  }
  const bold = headline?.kind === "text" && headline.text.length <= HEADLINE_MAX && !headline.text.includes("\n");
  return { headline, bold, rows };
}

/** A refusal's reason without mime's `; expected: {schema}`: the schema is for the agent. */
export function shortReason(reason: string): string {
  const i = reason.indexOf("; expected:");
  return i < 0 ? reason : reason.slice(0, i);
}
