import { useEffect, type ReactNode } from "react";
import { roleOf } from "../roleColor.ts";
import { roleColor } from "../style/tokens.ts";
import { go, pageHref } from "../route.ts";
import { useDayOfEgress, useInstance } from "../hooks.ts";
import type { TicketList } from "../model.ts";
import { Badge, Moment, Notice } from "./ui.tsx";
import {
  commitUrl,
  cronWords,
  fileUrl,
  githubRepo,
  refusalsByRole,
  refusalsFor,
  span,
  vmRoles,
  type InstanceInfo,
  type RoleInfo,
  type ScheduleInfo,
} from "../instanceView.ts";

function Ext({ href, children }: { href: string | undefined; children: ReactNode }) {
  return href ? (
    <a href={href} target="_blank" rel="noreferrer noopener">
      {children}
    </a>
  ) : (
    <>{children}</>
  );
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[8rem_1fr] gap-2">
      <dt className="text-muted">{label}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </div>
  );
}

/** A channel's end: a role's name in its colour (the instance's pick, else from its name); the human, the system and the rest stay neutral. */
function Endpoint({ name, picks }: { name: string; picks: Record<string, RoleInfo> }) {
  const role = roleOf(name);
  return role && picks[role] ? <span style={{ color: roleColor(role, picks[role].color) }}>{name}</span> : <>{name}</>;
}

function RoleCard({ name, role, info, refused }: { name: string; role: RoleInfo; info: InstanceInfo; refused: Map<string, number> | undefined }) {
  const { by, also } = refusalsFor(role.allow, refused);
  const file = role.instructions_file ? fileUrl(info.repo, info.commit.full, role.instructions_file) : undefined;
  return (
    <section aria-label={`Role ${name}`} className="panel min-w-0 space-y-3 p-3">
      <h3 className="text-lg font-semibold" style={{ color: roleColor(name, role.color) }}>
        {name}
      </h3>
      <dl className="space-y-1 text-sm">
        <Row label="GitHub App">{role.github_app ?? "none"}</Row>
        <Row label="Delivers">{role.delivers}</Row>
        <Row label="Repos">
          {role.repos.length === 0 ? (
            "none"
          ) : (
            <ul>
              {role.repos.map((r) => (
                <li key={r.repo}>
                  <Ext href={`https://github.com/${r.repo}`}>
                    <span className="font-mono">{r.repo}</span>
                  </Ext>{" "}
                  <span className="text-muted">{r.access}</span>
                </li>
              ))}
            </ul>
          )}
        </Row>
        <Row label="Allow">
          {role.allow.length === 0 ? (
            "none"
          ) : (
            <ul>
              {role.allow.map((a) => (
                <li key={a.rule}>
                  <span className="font-mono">{a.name}</span>
                  {a.ports && <span className="font-mono text-muted">:{a.ports}</span>}
                  {a.credential && (
                    <>
                      {" "}
                      <span className="text-muted">credential</span> <span className="font-mono">{a.credential}</span>
                    </>
                  )}
                  {by.has(a.name) && (
                    <>
                      {" "}
                      <Badge kind="refused">refused {by.get(a.name)} in 24h</Badge>
                    </>
                  )}
                </li>
              ))}
            </ul>
          )}
          {also.length > 0 && (
            <p className="mt-1 text-muted">
              also refused: {also.map(([k, n]) => `${k} (${n})`).join(", ")}
            </p>
          )}
        </Row>
        <Row label="Budget">
          {role.budget.turns} turns, {role.budget.turn_minutes} min a turn, {role.budget.tokens.toLocaleString("en-US")} tokens
        </Row>
        <Row label="Parking">
          {role.parking ? Object.entries(role.parking).map(([k, s]) => `${k} ${span(s)}`).join(", ") : "none"}
        </Row>
        <Row label="Drafts">{role.drafts}</Row>
        <Row label="Skills">{role.skills.length ? role.skills.join(", ") : "none"}</Row>
      </dl>
      <details>
        <summary className="cursor-pointer text-sm">Instructions</summary>
        <pre className="mt-2 max-h-96 overflow-auto whitespace-pre-wrap break-words text-xs">{role.instructions}</pre>
        {file && (
          <p className="mt-1 text-sm">
            <Ext href={file}>view on GitHub</Ext>
          </p>
        )}
      </details>
    </section>
  );
}

/** A type in a channel: its name (the platform's in muted text, the instance's in full), and its schema as text, collapsed. */
function TypeSchema({ name, platform, schema }: { name: string; platform: boolean; schema: string | undefined }) {
  const label = <span className={`font-mono ${platform ? "text-muted" : ""}`}>{name}</span>;
  return (
    <details data-type={name} data-origin={platform ? "platform" : "instance"} title={platform ? "platform type" : "instance type"}>
      <summary className="cursor-pointer">{label}</summary>
      {schema !== undefined && <pre className="mt-1 max-h-96 overflow-auto whitespace-pre-wrap break-words text-xs">{schema}</pre>}
    </details>
  );
}

/** What the instance's regisseur runs, read-only: the configuration, and the commit it loaded. */
export function InstanceConfig({ list }: { list?: TicketList }) {
  const q = useInstance();
  const day = useDayOfEgress();
  const info = q.data;
  if (!info) {
    return q.error ? (
      <Notice kind="refused" title="regisseur: not available">
        {q.error.message}
      </Notice>
    ) : (
      <p className="text-muted">Loading…</p>
    );
  }
  const refusals = day.data ? refusalsByRole(day.data, vmRoles(list?.tickets ?? [])) : new Map<string, Map<string, number>>();
  return <InstanceView info={info} refusals={refusals} stale={q.error?.message} />;
}

/** One schedule: when, the state its runs are made in, who follows, the next run, the last and its ticket. */
function ScheduleCard({ s }: { s: ScheduleInfo }) {
  return (
    <section id={`schedule-${s.name}`} aria-label={`Schedule ${s.name}`} className="panel min-w-0 space-y-3 p-3">
      <h3 className="text-lg font-semibold">{s.name}</h3>
      <dl className="space-y-1 text-sm">
        <Row label="When">{cronWords(s.cron, s.tz)}</Row>
        <Row label="State">{s.state}</Row>
        <Row label="Followed by">{s.followed_by ?? "no one"}</Row>
        <Row label="Next run">{s.next ? <Moment at={s.next} utc /> : "none"}</Row>
        <Row label="Last run">
          {s.last ? (
            <>
              <Moment at={s.last} utc />
              {s.last_ticket && (
                <>
                  {" · "}
                  <a href={pageHref(`/messages/${encodeURIComponent(s.last_ticket)}`)} onClick={(e) => {
                    if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
                    e.preventDefault();
                    go(`/messages/${encodeURIComponent(s.last_ticket!)}`);
                  }} className="font-mono">
                    {s.last_ticket}
                  </a>
                </>
              )}
            </>
          ) : (
            "not yet"
          )}
        </Row>
      </dl>
    </section>
  );
}

/** The page for an answer: what `GET /api/instance` said, and what barre refused by role. */
export function InstanceView({ info, refusals, stale }: { info: InstanceInfo; refusals: Map<string, Map<string, number>>; stale?: string }) {
  const tree = commitUrl(info.repo, info.commit.full);
  const toml = fileUrl(info.repo, info.commit.full, "instance.toml");
  const work = githubRepo(info.work);
  const schedules = info.schedules ?? [];
  // A link from a scheduled ticket lands on its schedule.
  useEffect(() => {
    const id = decodeURIComponent(location.hash.slice(1));
    if (id.startsWith("schedule-")) document.getElementById(id)?.scrollIntoView?.({ block: "start" });
  }, [schedules.length]);
  return (
    <div className="space-y-6">
      <section aria-labelledby="inst-h" className="space-y-2">
        <h2 id="inst-h" className="text-lg font-semibold">
          {info.name}
        </h2>
        <p>
          running{" "}
          {info.commit.short ? (
            <Ext href={tree}>
              <span className="font-mono">{info.commit.short}</span>
            </Ext>
          ) : (
            "unknown commit"
          )}
          , loaded <Moment at={info.loaded_at} utc />
          {toml && (
            <>
              {" "}
              · <Ext href={toml}>view instance.toml on GitHub</Ext>
            </>
          )}
        </p>
        {stale && <p className="text-sm text-muted">Showing the last answer: {stale}</p>}
        {info.warnings.length > 0 && (
          <div role="status" className="panel p-3 text-sm">
            <p className="font-semibold">Warnings</p>
            <ul className="list-disc pl-5">
              {info.warnings.map((w) => (
                <li key={w}>{w}</li>
              ))}
            </ul>
          </div>
        )}
      </section>
      <section aria-labelledby="roles-h" className="space-y-3">
        <h2 id="roles-h" className="text-lg font-semibold">
          Roles
        </h2>
        <div className="grid gap-3 md:grid-cols-2">
          {Object.entries(info.roles).map(([name, role]) => (
            <RoleCard key={name} name={name} role={role} info={info} refused={refusals.get(name)} />
          ))}
        </div>
      </section>
      {schedules.length > 0 && (
        <section aria-labelledby="sched-h" className="space-y-3">
          <h2 id="sched-h" className="text-lg font-semibold">
            Schedules
          </h2>
          <div className="grid gap-3 md:grid-cols-2">
            {schedules.map((s) => (
              <ScheduleCard key={s.name} s={s} />
            ))}
          </div>
        </section>
      )}
      <section aria-labelledby="chan-h" className="space-y-2">
        <h2 id="chan-h" className="text-lg font-semibold">
          Channels
        </h2>
        <div className="overflow-x-auto">
          <table className="w-full text-left text-sm">
            <thead className="text-muted">
              <tr>
                <th className="pr-3 font-normal">From</th>
                <th className="pr-3 font-normal">To</th>
                <th className="font-normal">Types</th>
              </tr>
            </thead>
            <tbody>
              {info.channels.map((c) => (
                <tr key={`${c.from}>${c.to}>${c.types.join()}`} className="border-t border-line align-top">
                  <td className="py-1 pr-3 font-mono"><Endpoint name={c.from} picks={info.roles} /></td>
                  <td className="py-1 pr-3 font-mono"><Endpoint name={c.to} picks={info.roles} /></td>
                  <td className="py-1">
                    <div className="flex flex-wrap gap-x-3">
                      {c.types.map((t) => (
                        <TypeSchema key={t} name={t} platform={info.platform_types.includes(t)} schema={info.schemas[t]} />
                      ))}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {info.types.length > 0 && <p className="text-sm text-muted">The instance's own types: {info.types.join(", ")}</p>}
      </section>
      <section aria-labelledby="wide-h" className="space-y-2">
        <h2 id="wide-h" className="text-lg font-semibold">
          Instance-wide
        </h2>
        <dl className="space-y-1 text-sm">
          <Row label="Max agents">{info.max_agents}</Row>
          <Row label="Work repo">
            <Ext href={work}>
              <span className="font-mono">{info.work}</span>
            </Ext>
          </Row>
          <Row label="Rules">
            {info.rules.length === 0 ? (
              "none"
            ) : (
              <ul>
                {info.rules.map((r) => (
                  <li key={`${r.event}>${r.action}`} className="font-mono">
                    {r.action} on {r.event}
                  </li>
                ))}
              </ul>
            )}
          </Row>
        </dl>
      </section>
    </div>
  );
}
