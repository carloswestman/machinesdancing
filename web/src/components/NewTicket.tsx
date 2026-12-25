import * as Tabs from "@radix-ui/react-tabs";
import { useLayoutEffect, useRef, useState } from "react";
import { ApiError, type Ticket } from "../model.ts";
import { Markdown } from "../markdown.tsx";
import { asksWhere, body, isClean, problems, render, reposFor, roleChoices, suggestId, type Choices, type Fields } from "../ticketForm.ts";
import * as write from "../write.ts";
import { WriteError } from "./Actions.tsx";
import { cn } from "./ui.tsx";
import { clearDraft, formKey, getDraft, setDraft } from "../drafts.ts";

const EMPTY: Fields = { id: "", title: "", text: "", repo: "", role: "" };

/** The fields typed and not yet sent for this form (the new ticket, or this draft being edited), if any. */
export function keptFields(ticket?: string): Fields | undefined {
  const raw = getDraft(formKey(ticket));
  if (!raw) return undefined;
  try {
    return { ...EMPTY, ...(JSON.parse(raw) as Partial<Fields>) };
  } catch {
    return undefined;
  }
}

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

/** A textarea that is as tall as its text, so the page scrolls and the box doesn't. */
function GrowingText(props: React.TextareaHTMLAttributes<HTMLTextAreaElement>) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const fit = () => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    if (el.scrollHeight) el.style.height = `${el.scrollHeight + el.offsetHeight - el.clientHeight}px`; // the border is outside scrollHeight
  };
  useLayoutEffect(() => {
    fit();
    window.addEventListener("resize", fit);
    return () => window.removeEventListener("resize", fit);
  });
  return <textarea ref={ref} {...props} />;
}

const TAB = cn("border-b-2 border-transparent px-3 py-1.5 text-sm text-muted", "data-[state=active]:border-active data-[state=active]:text-fg");

const INPUT = "w-full rounded-md border border-line bg-raised p-2 text-sm text-fg";

/** The form for a new ticket, or, with `draft`, for editing one (its id fixed). `done` is called after a write. */
export function TicketForm({ choices, draft, done, cancel, send = write.writeTicket }: { choices?: Choices; draft?: Ticket; done: () => void; cancel: () => void; send?: typeof write.writeTicket }) {
  const key = formKey(draft?.ticket);
  const [kept] = useState(() => keptFields(draft?.ticket));
  const start: Fields = { id: draft?.ticket ?? "", title: draft?.title ?? "", text: draft?.text ?? "", repo: draft?.repo ?? "", role: draft?.role ?? "" };
  const [f, setFields] = useState<Fields>(() => kept ?? start);
  const setF = (up: (o: Fields) => Fields) =>
    setFields((o) => {
      const n = up(o);
      // Kept only while it differs from where the form started.
      if ((Object.keys(start) as (keyof Fields)[]).every((k) => n[k] === start[k])) clearDraft(key);
      else setDraft(key, JSON.stringify(n));
      return n;
    });
  // Until the id is typed by hand, it follows the title.
  const [idTouched, setIdTouched] = useState(() => !!draft || (!!kept && kept.id !== suggestId(kept.title)));
  const [shown, setShown] = useState(false); // problems are shown after a first try
  const [tab, setTab] = useState("write");
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError>();
  const where = asksWhere(choices);
  const set = (k: keyof Fields, v: string) => {
    setConfirming(false);
    setF((o) => ({ ...o, [k]: v, ...(k === "title" && !idTouched ? { id: suggestId(v) } : {}) }));
  };
  const bad = problems(f, choices);
  const err = (k: keyof Fields) => (shown ? bad[k] : undefined);
  const offer = roleChoices(choices);
  // The roles to pick from; a draft's own role stays shown even if a ticket can no longer go to it.
  const roles = offer.roles.includes(f.role) || !f.role ? offer.roles : [...offer.roles, f.role];
  const repos = reposFor(choices, f.role);

  const submit = async (state: "draft" | "queued") => {
    setBusy(true);
    setError(undefined);
    try {
      await send(body(f, state));
      clearDraft(key);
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

  // Every role delivers messages: its tickets come from the Lead tab.
  if (!offer.form && !draft) {
    return (
      <div className="panel min-w-0 space-y-2 p-3" role="status">
        <p className="text-sm text-muted">No role of this instance takes a ticket that delivers a pull request. Tickets for its roles that deliver messages are started from the Lead tab.</p>
        <button type="button" className="btn" onClick={cancel}>
          Close
        </button>
      </div>
    );
  }

  return (
    <form
      aria-labelledby="new-ticket-h"
      className="panel min-w-0 space-y-3 p-3"
      noValidate
      onKeyDown={(e) => {
        if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !busy) {
          e.preventDefault();
          attempt("draft");
        }
      }}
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
              {offer.any ? <option value="">any (regisseur picks)</option> : <option value="">pick a role</option>}
              {roles.map((r) => (
                <option key={r} value={r}>
                  {r}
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
      <Tabs.Root value={tab} onValueChange={setTab} className="space-y-2">
        <Tabs.List className="flex border-b border-line" aria-label="Text and preview">
          <Tabs.Trigger value="write" className={TAB}>
            Write
          </Tabs.Trigger>
          <Tabs.Trigger value="preview" className={TAB}>
            Preview
          </Tabs.Trigger>
        </Tabs.List>
        <Tabs.Content value="write">
          <Field id="nt-text" label="Text, in Markdown. Ctrl or ⌘ + Enter saves it as a draft." error={err("text")}>
            <GrowingText id="nt-text" className={cn(INPUT, "block min-h-[12rem] resize-none overflow-hidden font-mono")} value={f.text} aria-invalid={!!err("text")} onChange={(e) => set("text", e.target.value)} />
          </Field>
        </Tabs.Content>
        <Tabs.Content value="preview" className="min-h-[8rem] min-w-0" aria-label="Preview of the text">
          <div className="max-w-prose">
            <Markdown text={f.text} />
          </div>
          {err("text") && <p className="text-xs text-refused">✕ {err("text")}</p>}
        </Tabs.Content>
      </Tabs.Root>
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
          <button type="button" className="btn" disabled={busy} onClick={() => {
              clearDraft(key);
              cancel();
            }}>
            Cancel
          </button>
        </div>
      )}
    </form>
  );
}
