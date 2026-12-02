import { useState } from "react";
import { ApiError, type Ticket } from "../model.ts";
import { Markdown } from "../markdown.tsx";
import { asksWhere, body, isClean, problems, render, reposFor, suggestId, type Choices, type Fields } from "../ticketForm.ts";
import * as write from "../write.ts";
import { WriteError } from "./Actions.tsx";
import { cn } from "./ui.tsx";

function Field({ id, label, error, children }: { id: string; label: string; error?: string; children: React.ReactNode }) {
  return (
    <div className="space-y-1">
      <label htmlFor={id} className="block text-xs text-muted">
        {label}
      </label>
      {children}
      {error && (
        <p id={`${id}-err`} className="text-xs text-refused">
          ✕ {error}
        </p>
      )}
    </div>
  );
}

const INPUT = "w-full rounded-md border border-line bg-raised p-2 text-sm text-fg";

/** The form for a new ticket, or, with `draft`, for editing one (its id fixed). `done` is called after a write. */
export function TicketForm({ choices, draft, done, cancel, send = write.writeTicket }: { choices?: Choices; draft?: Ticket; done: () => void; cancel: () => void; send?: typeof write.writeTicket }) {
  const [f, setF] = useState<Fields>({ id: draft?.ticket ?? "", title: draft?.title ?? "", text: draft?.text ?? "", repo: draft?.repo ?? "", role: draft?.role ?? "" });
  // Until the id is typed by hand, it follows the title.
  const [idTouched, setIdTouched] = useState(!!draft);
  const [shown, setShown] = useState(false); // problems are shown after a first try
  const [tab, setTab] = useState<"write" | "preview">("write");
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError>();
  const where = asksWhere(choices);
  const set = (k: keyof Fields, v: string) => {
    setConfirming(false);
    setF((o) => ({ ...o, [k]: v, ...(k === "title" && !idTouched ? { id: suggestId(v) } : {}) }));
  };
  const bad = problems(f);
  const err = (k: keyof Fields) => (shown ? bad[k] : undefined);
  const roles = choices?.roles ?? [];
  const repos = reposFor(choices, f.role);

  const submit = async (state: "draft" | "queued") => {
    setBusy(true);
    setError(undefined);
    try {
      await send(body(f, state));
      done();
    } catch (e) {
      setError(e instanceof ApiError ? e : new ApiError(e instanceof Error ? e.message : String(e)));
      setConfirming(false);
    } finally {
      setBusy(false);
    }
  };
  const attempt = (state: "draft" | "queued") => {
    setShown(true);
    if (!isClean(bad)) return;
    if (state === "queued") setConfirming(true);
    else void submit("draft");
  };

  return (
    <form
      aria-labelledby="new-ticket-h"
      className="panel min-w-0 space-y-3 p-3"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        attempt("queued");
      }}
    >
      <h3 id="new-ticket-h" className="font-semibold">
        {draft ? (
          <>
            Edit <span className="font-mono">{draft.ticket}</span>
          </>
        ) : (
          "New ticket"
        )}
      </h3>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field id="nt-title" label="Title" error={err("title")}>
          <input id="nt-title" className={INPUT} value={f.title} aria-invalid={!!err("title")} aria-describedby={err("title") ? "nt-title-err" : undefined} onChange={(e) => set("title", e.target.value)} />
        </Field>
        <Field id="nt-id" label={draft ? "Id (fixed)" : "Id, from the title; change it if you like"} error={err("id")}>
          <input
            id="nt-id"
            className={cn(INPUT, "font-mono")}
            value={f.id}
            readOnly={!!draft}
            aria-invalid={!!err("id")}
            aria-describedby={err("id") ? "nt-id-err" : undefined}
            onChange={(e) => {
              setIdTouched(true);
              set("id", e.target.value);
            }}
          />
        </Field>
        {where.role && (
          <Field id="nt-role" label="Role" error={err("role")}>
            <select id="nt-role" className={INPUT} value={f.role} onChange={(e) => set("role", e.target.value)}>
              <option value="">any (regisseur picks)</option>
              {roles.map((r) => (
                <option key={r.role} value={r.role}>
                  {r.role}
                </option>
              ))}
            </select>
          </Field>
        )}
        {where.repo && (
          <Field id="nt-repo" label="Repo" error={err("repo")}>
            <select id="nt-repo" className={INPUT} value={f.repo} onChange={(e) => set("repo", e.target.value)}>
              <option value="">any (regisseur picks)</option>
              {repos.map((r) => (
                <option key={r} value={r}>
                  {r}
                </option>
              ))}
            </select>
          </Field>
        )}
      </div>
      <div role="group" aria-label="Text and preview" className="flex gap-1 md:hidden">
        {(["write", "preview"] as const).map((t) => (
          <button key={t} type="button" className="btn" aria-pressed={tab === t} onClick={() => setTab(t)}>
            {t === "write" ? "Text" : "Preview"}
          </button>
        ))}
      </div>
      <div className="grid gap-3 md:grid-cols-2">
        <div className={cn(tab !== "write" && "hidden md:block")}>
          <Field id="nt-text" label="Text, in Markdown" error={err("text")}>
            <textarea id="nt-text" className={cn(INPUT, "font-mono")} rows={14} value={f.text} aria-invalid={!!err("text")} onChange={(e) => set("text", e.target.value)} />
          </Field>
        </div>
        <div className={cn("min-w-0", tab !== "preview" && "hidden md:block")}>
          <p className="mb-1 text-xs text-muted">Preview</p>
          <div className="min-h-[8rem] rounded-md border border-line p-2" aria-label="Preview of the text">
            <Markdown text={f.text} />
          </div>
        </div>
      </div>
      {error && <WriteError error={error} />}
      {confirming && (
        <div className="space-y-2" aria-label="The ticket as it will be written">
          <p className="text-sm">
            This is <span className="font-mono">tickets/{f.id}.md</span>, exactly as it will be written and queued:
          </p>
          <pre className="overflow-x-auto whitespace-pre-wrap rounded-md border border-line bg-raised p-2 font-mono text-xs [overflow-wrap:anywhere]">{render(f, "queued", draft?.origin)}</pre>
          <div className="flex flex-wrap gap-2">
            <button type="button" className="btn" disabled={busy} onClick={() => void submit("queued")}>
              {busy ? "Queueing…" : "Queue it"}
            </button>
            <button type="button" className="btn" disabled={busy} onClick={() => setConfirming(false)}>
              Keep editing
            </button>
          </div>
        </div>
      )}
      {!confirming && (
        <div className="flex flex-wrap gap-2">
          <button type="button" className="btn" disabled={busy} onClick={() => attempt("draft")}>
            {busy ? "Saving…" : "Save as draft"}
          </button>
          <button type="submit" className="btn" disabled={busy}>
            Queue
          </button>
          <button type="button" className="btn" disabled={busy} onClick={cancel}>
            Cancel
          </button>
        </div>
      )}
    </form>
  );
}
