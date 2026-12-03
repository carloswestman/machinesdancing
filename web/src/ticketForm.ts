// What the New ticket form knows about a ticket: the id it suggests, the check against ticket.json
// (the file regisseur itself checks with, imported at build time, not copied), and the file as it will
// be written. Pure: no DOM.

import schema from "../../crates/regisseur/types/ticket.json" with { type: "json" };

export interface Fields {
  id: string;
  title: string;
  text: string;
  repo: string;
  role: string;
}

export type Problems = Partial<Record<keyof Fields, string>>;

/** What a role can be written for, as regisseur's `ls` says (`choices`). */
export interface Choices {
  roles: { role: string; repos: string[]; delivers?: string }[];
}

interface Rule {
  type?: string;
  pattern?: string;
  minLength?: number;
  maxLength?: number;
}

const authored = schema.$defs.authored as { required: string[]; properties: Record<string, Rule> };

/** regisseur takes no more than this much text (docs/design/regisseur.md, `write`). */
export const MAX_TEXT = 64 * 1024;

/** An id from a title: lowercase letters and digits, dashes between, no more than the schema's length. */
export function suggestId(title: string): string {
  const max = authored.properties.id.maxLength ?? 64;
  return title
    .normalize("NFKD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+/, "")
    .slice(0, max)
    .replace(/-+$/, "");
}

const NAMES: Record<string, string> = {
  id: "the id",
  title: "the title",
  text: "the text",
  repo: "the repo",
  role: "the role",
};

function check(field: string, value: string, hint?: string): string | undefined {
  const rule = authored.properties[field];
  if (value === "" && authored.required.includes(field)) return `${NAMES[field]} is required`;
  if (rule.minLength && value.length < rule.minLength) return `${NAMES[field]} is required`;
  if (rule.maxLength && value.length > rule.maxLength) return `${NAMES[field]} is over ${rule.maxLength} characters`;
  if (rule.pattern && !new RegExp(rule.pattern).test(value)) return hint ?? `${NAMES[field]} doesn't match ${rule.pattern}`;
  return undefined;
}

const HINTS: Record<string, string> = {
  id: "the id is lowercase letters, digits and dashes, and starts with a letter or a digit",
  role: "the role is lowercase letters, digits and dashes",
  repo: "the repo is OWNER/REPO",
};

/** What's wrong with the fields, by field, against `$defs/authored` of ticket.json; empty if nothing. An empty repo or role is left out, so it isn't checked. */
export function problems(f: Fields): Problems {
  const out: Problems = {};
  const set = (k: keyof Fields, m: string | undefined) => {
    if (m) out[k] = m;
  };
  set("id", check("id", f.id, HINTS.id));
  set("title", check("title", f.title.trim()));
  if (f.title.trim() === "" && !out.title) out.title = "the title is required";
  if (f.repo !== "") set("repo", check("repo", f.repo, HINTS.repo));
  if (f.role !== "") set("role", check("role", f.role, HINTS.role));
  if (new TextEncoder().encode(f.text).length > MAX_TEXT) out.text = `the text is over ${MAX_TEXT / 1024} KiB`;
  return out;
}

export const isClean = (p: Problems) => Object.keys(p).length === 0;

/** The request body of `POST /api/tickets`: repo and role only when there's a value. */
export function body(f: Fields, state: "draft" | "queued") {
  return {
    id: f.id,
    title: f.title,
    text: f.text,
    ...(f.repo ? { repo: f.repo } : {}),
    ...(f.role ? { role: f.role } : {}),
    state,
  };
}

const yamlStr = (s: string) => JSON.stringify(s);

/** The file as regisseur writes it (crates/regisseur/src/author.rs): front matter, then the text. `origin` is a proposed draft's: never in the form, never sent, and kept by regisseur; it's shown here only because it stays in the file. */
export function render(f: Fields, state: "draft" | "queued", origin?: string | null): string {
  let out = `---\ntitle: ${yamlStr(f.title)}\n`;
  if (f.repo) out += `repo: ${yamlStr(f.repo)}\n`;
  if (f.role) out += `role: ${yamlStr(f.role)}\n`;
  out += `state: ${state}\n`;
  if (origin) out += `origin: ${yamlStr(origin)}\n`;
  out += "---\n";
  if (f.text.trim() !== "") out += `\n${f.text.trim()}\n`;
  return out;
}

/** The repos a role works on, or all the instance's if no role is chosen. */
export function reposFor(c: Choices | undefined, role: string): string[] {
  const roles = (c?.roles ?? []).filter((r) => !role || r.role === role);
  return [...new Set(roles.flatMap((r) => r.repos))];
}

/** Whether the form asks for repo and role: only an instance with more than one of either. */
export function asksWhere(c: Choices | undefined): { role: boolean; repo: boolean } {
  const roles = c?.roles ?? [];
  const repos = reposFor(c, "");
  return { role: roles.length > 1, repo: repos.length > 1 };
}
