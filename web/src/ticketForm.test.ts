import test from "node:test";
import assert from "node:assert/strict";
import { asksWhere, roleChoices, body, isClean, problems, render, reposFor, suggestId, type Fields } from "./ticketForm.ts";
import { blocks } from "./markdown.ts";

const ok: Fields = { id: "fix-it", title: "Fix it", text: "Do it.\n", repo: "", role: "" };

test("an id is suggested from the title", () => {
  assert.equal(suggestId("Fix the Graph's  jump!"), "fix-the-graph-s-jump");
  assert.equal(suggestId("  --Éclair  "), "eclair");
  assert.equal(suggestId("!!!"), "");
  assert.ok(suggestId("a".repeat(100)).length <= 64);
});

test("the schema's own rules refuse what regisseur would", () => {
  assert.ok(isClean(problems(ok)));
  assert.match(problems({ ...ok, id: "Fix It" }).id!, /lowercase/);
  assert.match(problems({ ...ok, id: "-x" }).id!, /lowercase/);
  assert.equal(problems({ ...ok, id: "" }).id, "the id is required");
  assert.match(problems({ ...ok, id: "a".repeat(65) }).id!, /64/);
  assert.equal(problems({ ...ok, title: "  " }).title, "the title is required");
  assert.match(problems({ ...ok, repo: "nope" }).repo!, /OWNER\/REPO/);
  assert.match(problems({ ...ok, role: "Worker" }).role!, /role/);
  assert.match(problems({ ...ok, text: "x".repeat(65 * 1024) }).text!, /64 KiB/);
});

test("the request leaves out a repo and a role that aren't chosen", () => {
  assert.deepEqual(body(ok, "draft"), { id: "fix-it", title: "Fix it", text: "Do it.\n", state: "draft" });
  assert.deepEqual(body({ ...ok, role: "worker", repo: "o/r" }, "queued").role, "worker");
});

test("the file is shown as regisseur writes it", () => {
  assert.equal(render({ ...ok, title: 'Say: "hi"', role: "worker", repo: "o/r" }, "queued"), '---\ntitle: "Say: \\"hi\\""\nrepo: "o/r"\nrole: "worker"\nstate: queued\n---\n\nDo it.\n');
  assert.equal(render({ ...ok, text: "  \n" }, "draft"), '---\ntitle: "Fix it"\nstate: draft\n---\n');
});

test("repo and role are asked only when there's a choice", () => {
  const one = { roles: [{ role: "worker", repos: ["o/r"] }] };
  const many = { roles: [{ role: "worker", repos: ["o/r", "o/s"] }, { role: "lead", repos: ["o/r"] }] };
  assert.deepEqual(asksWhere(undefined), { role: false, repo: false });
  assert.deepEqual(asksWhere(one), { role: false, repo: false });
  assert.deepEqual(asksWhere(many), { role: true, repo: true });
  assert.deepEqual(reposFor(many, "lead"), ["o/r"]);
  assert.deepEqual(reposFor(many, ""), ["o/r", "o/s"]);
});

test("markdown is read as blocks, never as HTML", () => {
  const b = blocks("# Title\n\ntext <script>x</script>\nmore\n\n- a\n- b\n\n```\ncode\n```");
  assert.deepEqual(b.map((x) => x.kind), ["heading", "para", "list", "code"]);
  assert.equal((b[1] as { text: string }).text, "text <script>x</script>\nmore");
});

test("a draft an agent proposed keeps its origin through an edit", () => {
  const draft = { ticket: "fix-it", title: "Fix it", text: "Do it.\n", state: "draft", origin: "worker:cfb213e9", origin_ticket: "l3-propose" };
  const fields: Fields = { id: draft.ticket, title: "Fix it better", text: draft.text, repo: "", role: "" };
  // The form has no origin to send: regisseur keeps the one in the file.
  assert.ok(!("origin" in body(fields, "draft")));
  assert.ok(!("origin" in body(fields, "queued")));
  // The file shown still says it.
  assert.match(render(fields, "draft", draft.origin), /state: draft\norigin: "worker:cfb213e9"\n---\n/);
  assert.doesNotMatch(render(fields, "draft"), /origin/);
});

test("a list's items take their wrapped lines and nested bullets; a paragraph's lines are one", () => {
  const [l] = blocks("1. **one** wraps\n   onto a second line\n   - nested a\n     wrapped\n   - nested b\n2. two\n\n3. three");
  assert.equal(blocks("1. **one** wraps\n   onto a second line\n   - nested a\n     wrapped\n   - nested b\n2. two\n\n3. three").length, 1);
  assert.ok(l.kind === "list" && l.ordered && l.start === 1);
  if (l.kind !== "list") return;
  assert.deepEqual(l.items.map((i) => i.text), ["**one** wraps\nonto a second line", "two", "three"]);
  assert.deepEqual(l.items[0].sub?.items.map((i) => i.text), ["nested a\nwrapped", "nested b"]);
  assert.equal(l.items[0].sub?.ordered, false);
  const [p] = blocks("a wrapped\nparagraph\n");
  assert.deepEqual(p, { kind: "para", text: "a wrapped\nparagraph" });
});

const role = (r: string, delivers: string) => ({ role: r, repos: ["o/r"], delivers });

test("the form's role choices: one pull-request role, two, and messages only", () => {
  // One: "any" is offered, and it is that role.
  const one = { roles: [role("builder", "pull-request")] };
  assert.deepEqual(roleChoices(one), { form: true, roles: ["builder"], any: true, pick: false });
  assert.deepEqual(asksWhere(one), { role: false, repo: false });
  assert.deepEqual(problems(ok, one), {});
  // A messages role beside it isn't offered; the choice stays, as it was, with "any".
  const both = { roles: [role("builder", "pull-request"), role("coordinator", "messages")] };
  assert.deepEqual(roleChoices(both), { form: true, roles: ["builder"], any: true, pick: false });
  assert.deepEqual(asksWhere(both), { role: true, repo: false });
  // Two: no "any"; one must be picked.
  const two = { roles: [role("builder", "pull-request"), role("fixer", "pull-request"), role("coordinator", "messages")] };
  assert.deepEqual(roleChoices(two), { form: true, roles: ["builder", "fixer"], any: false, pick: true });
  assert.deepEqual(asksWhere(two), { role: true, repo: false });
  assert.match(problems(ok, two).role ?? "", /required/);
  assert.deepEqual(problems({ ...ok, role: "fixer" }, two), {});
  // Messages only: no form.
  const msgs = { roles: [role("coordinator", "messages")] };
  assert.deepEqual(roleChoices(msgs), { form: false, roles: [], any: false, pick: false });
  // Not known yet: the form works as it always did.
  assert.deepEqual(roleChoices(undefined), { form: true, roles: [], any: true, pick: false });
  // Repos are those of the roles a ticket can go to.
  assert.deepEqual(reposFor({ roles: [role("builder", "pull-request"), { role: "coordinator", repos: ["o/read"], delivers: "messages" }] }, ""), ["o/r"]);
});
