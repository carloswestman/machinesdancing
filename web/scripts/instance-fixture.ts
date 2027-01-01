// Made-up answers of regisseur's `instance` op, for the tests and the screenshots. No real
// instance, host or credential: the names are invented, and a credential is only a name.
import type { InstanceInfo } from "../src/instanceView.ts";

const FULL = "0123456789abcdef0123456789abcdef01234567";

export function made(name: string, full = FULL): InstanceInfo {
  return {
    name,
    repo: `https://github.com/example/${name}-instance`,
    commit: { short: full.slice(0, 7), full },
    loaded_at: "2026-12-01T09:30:00Z",
    work: `https://github.com/example/${name}-work`,
    max_agents: 3,
    rules: [
      { event: "review.submitted", action: "send-review" },
      { event: "main.updated", action: "update-branches" },
    ],
    roles: {
      worker: {
        github_app: `${name}-worker`,
        delivers: "pull-request",
        repos: [{ repo: `example/${name}-app`, access: "write" }],
        allow: [
          { rule: "api.anthropic.com@claude", name: "api.anthropic.com", ports: null, credential: "claude" },
          { rule: "github.com@github-git", name: "github.com", ports: null, credential: "github-git" },
          { rule: "registry.npmjs.org:443", name: "registry.npmjs.org", ports: "443", credential: null },
        ],
        budget: { turns: 30, turn_minutes: 60, tokens: 5_000_000 },
        parking: { review: 600, question: 1800 },
        drafts: 3,
        skills: ["testing"],
        instructions: `You are the ${name} worker.\n<script>window.pwned = 1</script>\nOpen a pull request.`,
        instructions_file: "roles/worker.md",
      },
      lead: {
        github_app: `${name}-lead`,
        delivers: "messages",
        repos: [{ repo: `example/${name}-app`, access: "read" }],
        allow: [{ rule: "api.anthropic.com@claude", name: "api.anthropic.com", ports: null, credential: "claude" }],
        budget: { turns: 50, turn_minutes: 30, tokens: 2_000_000 },
        drafts: 5,
        skills: [],
        instructions: "Talk with the human.",
        instructions_file: null,
      },
    },
    channels: [
      { from: "system", to: "worker", types: ["task", "not-ready"] },
      { from: "lead", to: "worker", types: ["deploy-window"] },
      { from: "worker", to: "system", types: ["ready-for-review", "propose-ticket"] },
    ],
    types: ["deploy-window"],
    platform_types: ["task", "not-ready", "ready-for-review", "propose-ticket"],
    schemas: {
      task: '{\n  "title": "task",\n  "description": "The work, from the system."\n}',
      "not-ready": '{\n  "title": "not-ready"\n}',
      "ready-for-review": '{\n  "title": "ready-for-review"\n}',
      "propose-ticket": '{\n  "title": "propose-ticket"\n}',
      "deploy-window": '{\n  "title": "deploy-window",\n  "description": "Made up: an instance\'s own type <b>x</b>."\n}',
    },
    warnings: ["type question: no x-headline (the field its message leads with)"],
  };
}

/** Two made-up schedules, as regisseur's `instance` op says them. */
export const SCHEDULES: NonNullable<InstanceInfo["schedules"]> = [
  { name: "quality-check", cron: "0 7 * * 1-5", tz: "UTC", state: "queued", followed_by: "lead", next: "2026-12-02T07:00:00Z", last: "2026-12-01T07:00:00Z", last_ticket: "quality-check-20261201" },
  { name: "dependency-sweep", cron: "*/90 3 1,15 * *", tz: "Europe/Berlin", state: "draft", followed_by: null, next: "2026-12-15T02:00:00Z", last: null, last_ticket: null },
];
