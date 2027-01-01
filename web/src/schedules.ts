// What the schedule pages and the schedule form know: a schedule as regisseur's `schedules` op says it,
// the form's fields and what's wrong with them, and the request that writes one. Pure: no DOM.

import { cronWords } from "./instanceView.ts";

/** A ticket a schedule made, as `schedules` lists it, newest first. */
export interface ScheduleRun {
  ticket: string;
  title: string;
  state: string;
  /** Why it finished: "nothing to do: …", a merge, a cancel. */
  reason?: string | null;
}

/** A schedule (docs/design/schedules.md): its file's fields, its template, when it runs next, and the tickets it made. A file that doesn't parse has only its name and `error`. */
export interface Schedule {
  name: string;
  error?: string;
  title?: string;
  role?: string | null;
  repo?: string | null;
  /** The template's text. */
  text?: string;
  cron?: string;
  tz?: string;
  /** The state the runs are made in. */
  state?: string;
  followed_by?: string | null;
  paused?: boolean;
  /** The next run, RFC 3339; none when paused. */
  next?: string | null;
  last?: string | null;
  last_ticket?: string | null;
  runs?: ScheduleRun[];
}

/** What the form edits; a ticket's `Fields` with the schedule's own. `id` is the schedule's name. */
export interface ScheduleFields {
  cron: string;
  tz: string;
  state: string;
  followed_by: string;
}

export const EMPTY_SCHEDULE: ScheduleFields = { cron: "", tz: "UTC", state: "queued", followed_by: "" };

export const scheduleFields = (s?: Schedule): ScheduleFields => (s ? { cron: s.cron ?? "", tz: s.tz ?? "UTC", state: s.state ?? "queued", followed_by: s.followed_by ?? "" } : EMPTY_SCHEDULE);

/** The lead roles a schedule may be followed by: those that deliver messages. */
export const leadRoles = (c?: { roles: { role: string; delivers?: string }[] }): string[] => (c?.roles ?? []).filter((r) => r.delivers === "messages").map((r) => r.role);

/** What's wrong with the schedule's own fields, by field; regisseur checks the rest (the zone, the roles). */
export function scheduleProblems(f: ScheduleFields & { id: string }): Partial<Record<"cron" | "tz" | "state", string>> {
  const out: Partial<Record<"cron" | "tz" | "state", string>> = {};
  if (f.cron.trim().split(/\s+/).filter(Boolean).length !== 5) out.cron = "the cron has five fields: minute hour day month weekday";
  if (f.tz.trim() === "") out.tz = "the zone is required: UTC, or one like Europe/Paris";
  return out;
}

/** The request body of `POST /api/schedules`: name, the template's fields and the timing; role, repo and followed_by only with a value. */
export function scheduleBody(f: { id: string; title: string; text: string; repo: string; role: string } & ScheduleFields) {
  return {
    name: f.id,
    title: f.title,
    text: f.text,
    ...(f.repo ? { repo: f.repo } : {}),
    ...(f.role ? { role: f.role } : {}),
    cron: f.cron.trim(),
    tz: f.tz.trim(),
    state: f.state,
    ...(f.followed_by ? { followed_by: f.followed_by } : {}),
  };
}

/** A schedule's line of facts, in words: "weekdays at 07:00 UTC". */
export const when = (s: Schedule): string => (s.cron ? cronWords(s.cron, s.tz ?? "UTC") : "");
