// The Instance page's logic, without the DOM: what regisseur's `instance` answers, the links built
// from it, and which refusals of barre's belong to which role. Nothing here is a value of a credential:
// the answer names them and holds none.

export interface AllowRule {
  rule: string;
  name: string;
  ports: string | null;
  credential: string | null;
}
export interface RoleInfo {
  github_app: string | null;
  delivers: string;
  repos: { repo: string; access: "read" | "write" }[];
  allow: AllowRule[];
  budget: { turns: number; turn_minutes: number; tokens: number };
  /** In seconds, by the state it parks in; none when the role isn't parked. */
  parking?: Record<string, number>;
  drafts: number;
  skills: string[];
  instructions: string;
  /** The role's file in the instance repo; none for the lifecycle's default. */
  instructions_file: string | null;
  /** The palette name the instance picked for the role; none (null) when the app takes one from its name. Absent from an older regisseur. */
  color?: string | null;
}
/** A schedule as regisseur's `instance` op says it (docs/design/schedules.md). */
export interface ScheduleInfo {
  name: string;
  cron: string;
  tz: string;
  /** The state the runs are made in. */
  state: string;
  followed_by: string | null;
  /** The next run, RFC 3339; none when the cron has none. */
  next: string | null;
  last?: string | null;
  last_ticket?: string | null;
}
export interface InstanceInfo {
  name: string;
  /** The instance repo's URL. */
  repo: string;
  commit: { short: string | null; full: string | null };
  loaded_at: string;
  work: string;
  max_agents: number;
  /** Whether Post on a proposed review posts it, as regisseur's App (`post_reviews`). Absent from an older regisseur. */
  post_reviews?: boolean;
  rules: { event: string; action: string }[];
  roles: Record<string, RoleInfo>;
  channels: { from: string; to: string; types: string[] }[];
  /** The instance's own types. */
  types: string[];
  /** The platform's types (all of them, not only those the channels carry). */
  platform_types: string[];
  /** The schema of each type a channel carries, as the text of its file. */
  schemas: Record<string, string>;
  warnings: string[];
  /** Absent from an older regisseur, and when the instance has none. */
  schedules?: ScheduleInfo[];
}

const GITHUB = /^https:\/\/github\.com\/([A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+?)(?:\.git)?\/?$/;
const SHA = /^[0-9a-f]{7,64}$/;

/** `https://github.com/OWNER/REPO`, if `url` is a GitHub repo's. */
export function githubRepo(url: string | undefined | null): string | undefined {
  const m = url ? GITHUB.exec(url) : null;
  return m ? `https://github.com/${m[1]}` : undefined;
}

/** The commit's tree on GitHub, only for a GitHub repo and a hash. */
export function commitUrl(repo: string, full: string | null): string | undefined {
  const base = githubRepo(repo);
  return base && full && SHA.test(full) ? `${base}/tree/${full}` : undefined;
}

/** A file of the instance repo at the running commit. */
export function fileUrl(repo: string, full: string | null, path: string): string | undefined {
  const base = githubRepo(repo);
  return base && full && SHA.test(full) && /^[A-Za-z0-9_./-]+$/.test(path) && !path.split("/").includes("..") ? `${base}/blob/${full}/${path}` : undefined;
}

/** `30m` for seconds: the largest whole unit. */
export function span(seconds: number): string {
  if (seconds % 3600 === 0) return `${seconds / 3600}h`;
  if (seconds % 60 === 0) return `${seconds / 60}m`;
  return `${seconds}s`;
}

interface Counted {
  endpoints: { key: string; refused: number[]; agents: string[] }[];
}

/**
 * What barre refused, by role and endpoint, over the counted window. An endpoint's count is a role's
 * only when every VM that reached it is a VM of that role, as the tickets' agents say: a count of
 * several roles' VMs is nobody's alone, and a VM that is gone has no role.
 */
export function refusalsByRole(counted: Counted, vmRole: Map<string, string>): Map<string, Map<string, number>> {
  const out = new Map<string, Map<string, number>>();
  for (const e of counted.endpoints) {
    const n = e.refused.reduce((a, b) => a + b, 0);
    if (n === 0) continue;
    const roles = new Set(e.agents.map((vm) => vmRole.get(vm)));
    if (roles.size !== 1) continue;
    const [role] = roles;
    if (role === undefined) continue;
    const m = out.get(role) ?? new Map<string, number>();
    m.set(e.key, (m.get(e.key) ?? 0) + n);
    out.set(role, m);
  }
  return out;
}

/** The VM to role of the live agents of the tickets listed. */
export function vmRoles(tickets: { agents?: { vm: string; role: string }[] }[]): Map<string, string> {
  const m = new Map<string, string>();
  for (const t of tickets) for (const a of t.agents ?? []) m.set(a.vm, a.role);
  return m;
}

/** An allowed name's refusals, and the names refused that the list doesn't have. */
export function refusalsFor(allow: AllowRule[], refused: Map<string, number> | undefined): { by: Map<string, number>; also: [string, number][] } {
  const by = new Map<string, number>();
  const names = new Set(allow.map((a) => a.name));
  const also: [string, number][] = [];
  for (const [key, n] of refused ?? []) {
    if (names.has(key)) by.set(key, n);
    else also.push([key, n]);
  }
  also.sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  return { by, also };
}

const DAYS = ["Sundays", "Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays"];
const num = (s: string, max: number, min = 0): number | undefined => (/^\d{1,2}$/.test(s) && Number(s) >= min && Number(s) <= max ? Number(s) : undefined);

/** A schedule's time in words where the cron is simple ("weekdays at 07:00 UTC"); else the cron as written, with the zone. */
export function cronWords(cron: string, tz: string): string {
  const written = `${cron.trim()} (${tz})`;
  const f = cron.trim().split(/\s+/);
  if (f.length !== 5) return written;
  const [mi, h, dom, mon, dow] = f;
  const minute = num(mi, 59);
  const hour = num(h, 23);
  if (minute === undefined || hour === undefined || mon !== "*") return written;
  const at = `${String(hour).padStart(2, "0")}:${String(minute).padStart(2, "0")} ${tz}`;
  if (dom === "*" && dow === "*") return `every day at ${at}`;
  if (dom === "*" && /^(1-5|MON-FRI)$/i.test(dow)) return `weekdays at ${at}`;
  if (dom === "*" && /^(0,6|6,0|6-7|SAT,SUN)$/i.test(dow)) return `weekends at ${at}`;
  const d = dom === "*" ? num(dow, 7) : undefined;
  if (d !== undefined) return `${DAYS[d % 7]} at ${at}`;
  const n = dow === "*" ? num(dom, 31, 1) : undefined;
  if (n !== undefined) return `day ${n} of each month at ${at}`;
  return written;
}
