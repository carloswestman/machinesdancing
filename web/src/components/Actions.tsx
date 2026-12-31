import { useEffect, useRef, useState } from "react";
import { ApiError, askable, formatWait, isFinished, safeUrl, type Ask, type Ticket, type Waiting } from "../model.ts";
import { Badge, Notice, cn } from "./ui.tsx";
import { go, pageHref } from "../route.ts";
import { clearDraft, getDraft, noteKey, setDraft } from "../drafts.ts";

/** `useState` for a text that is kept under `key` until it is sent (see drafts.ts). */
export function useDraft(key: string | undefined): [string, (t: string) => void, () => void] {
  const [text, set] = useState(() => (key ? getDraft(key) : ""));
  const [at, setAt] = useState(key);
  if (at !== key) {
    setAt(key);
    set(key ? getDraft(key) : "");
  }
  return [
    text,
    (t) => {
      set(t);
      if (key) setDraft(key, t);
    },
    () => {
      set("");
      if (key) clearDraft(key);
    },
  ];
}

/** A server's refusal or failure, shown as one: its words, and which tool said them. */
export function WriteError({ error }: { error: ApiError }) {
  return (
    <Notice kind={error.available ? "refused" : "blocked"} title={error.tool ? `${error.tool}: ${error.message}` : error.message}>
      Nothing was sent or changed.
    </Notice>
  );
}

export function toError(e: unknown): ApiError {
  return e instanceof ApiError ? e : new ApiError(e instanceof Error ? e.message : String(e));
}

/** The box under an open question. `send` resolves when the answer is in the record. */
export function AnswerBox({ send, draftKey }: { send: (text: string) => Promise<void>; draftKey?: string }) {
  const [text, setText, clearText] = useDraft(draftKey);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError>();
  const empty = text.trim() === "";
  const submit = async () => {
    if (empty || busy) return;
    setBusy(true);
    setError(undefined);
    try {
      await send(text);
      clearText();
    } catch (e) {
      setError(toError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      className="mt-2 space-y-2"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <label className="block text-xs text-muted" htmlFor="answer-box">
        Your answer, sent to the agent as the human
      </label>
      <textarea
        id="answer-box"
        className="w-full rounded-md border border-line bg-raised p-2 text-sm text-fg"
        rows={3}
        maxLength={3000}
        value={text}
        disabled={busy}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
            e.preventDefault();
            void submit();
          }
        }}
      />
      {error && <WriteError error={error} />}
      <button type="submit" className="btn" disabled={empty || busy}>
        {busy ? "Sending…" : "Answer"}
      </button>
    </form>
  );
}

/**
 * The box under the Conversation, to say something to a ticket's agent. `send` resolves when the
 * note is in the record; with several agents, `agents` lists them and the human picks one.
 */
export function AskBox({ send, agents = [], review = false, label = "Ask or tell the agent", disabled = false, draftKey }: { send: Ask; agents?: string[]; review?: boolean; label?: string; disabled?: boolean; draftKey?: string }) {
  const [text, setText, clearText] = useDraft(draftKey);
  const [to, setTo] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError>();
  const area = useRef<HTMLTextAreaElement>(null);
  const refocus = useRef(false);
  const empty = text.trim() === "";
  const target = agents.length > 1 ? (agents.includes(to) ? to : agents[0]) : undefined;
  // A disabled textarea loses focus: it comes back once the note is sent.
  useEffect(() => {
    if (!busy && refocus.current) {
      refocus.current = false;
      area.current?.focus();
    }
  }, [busy]);
  const submit = async () => {
    if (empty || busy) return;
    setBusy(true);
    setError(undefined);
    try {
      await send(text, target);
      clearText();
      refocus.current = true;
    } catch (e) {
      setError(toError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      className="mt-2 space-y-2"
      aria-label="Ask the agent"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <label className="block text-sm font-semibold" htmlFor="ask-box">
        {label}
      </label>
      {target !== undefined && (
        <select aria-label="To which agent" className="rounded-md border border-line bg-raised p-1 font-mono text-xs text-fg" value={target} disabled={busy} onChange={(e) => setTo(e.target.value)}>
          {agents.map((a) => (
            <option key={a}>{a}</option>
          ))}
        </select>
      )}
      <textarea
        id="ask-box"
        ref={area}
        className="w-full rounded-md border border-line bg-raised p-2 text-sm text-fg"
        rows={3}
        value={text}
        disabled={busy || disabled}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
            e.preventDefault();
            void submit();
          }
        }}
      />
      <p className="text-xs text-muted">
        A note costs a turn of this ticket's budget. {review ? "It wakes the agent for a turn." : "The agent reads it when its current turn ends."}
      </p>
      {error && <WriteError error={error} />}
      <button type="submit" className="btn" disabled={empty || busy || disabled}>
        {busy ? "Sending…" : "Send"}
      </button>
    </form>
  );
}

/** The Ask box for a ticket, when it has an agent and isn't finished. */
export function AskUnder({ ticket, ask, room = false }: { ticket?: Ticket; ask?: Ask; room?: boolean }) {
  if (!ticket || !ask) return null;
  // A note to a room goes to its members, not to one agent: no agent to pick, and none needed.
  const agents = room ? [] : askable(ticket);
  if (!room && agents.length === 0) return null;
  if (room && (isFinished(ticket) || ticket.error)) return null;
  return <AskBox send={ask} draftKey={noteKey(ticket.ticket)} agents={agents} review={ticket.state === "review"} />;
}

/** Stop, behind a confirmation in the page that says what it does. */
export function StopButton({ ticket, stop, close }: { ticket: string; stop: () => Promise<void>; close?: boolean }) {
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError>();
  const confirm = async () => {
    setBusy(true);
    setError(undefined);
    try {
      await stop();
      setAsking(false);
    } catch (e) {
      setError(toError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="space-y-2">
      {error && <WriteError error={error} />}
      {!asking ? (
        <button type="button" className={cn("btn", "btn-danger")} onClick={() => setAsking(true)}>
          {close ? "Close the lead" : "Stop this ticket"}
        </button>
      ) : (
        <div role="alertdialog" aria-labelledby="stop-h" aria-describedby="stop-d" className="panel space-y-2 p-3">
          <p id="stop-h" className="font-semibold">
            {close ? "Close the lead?" : <>Stop <span className="font-mono">{ticket}</span>?</>}
          </p>
          <p id="stop-d" className="text-sm text-muted">
            {close ? (
              <>The lead ends and its VM is removed; a turn in progress is lost. Its conversation stays in the record, and the drafts it proposed stay as they are. <span className="font-mono">{ticket}</span> becomes <strong className="text-fg">cancelled</strong>. This can't be undone from here.</>
            ) : (
              <>The ticket becomes <strong className="text-fg">cancelled</strong> and its VM is removed. An agent in the middle of a turn loses that turn. This can't be undone from here.</>
            )}
          </p>
          <div className="flex gap-2">
            <button type="button" className={cn("btn", "btn-danger")} disabled={busy} onClick={() => void confirm()}>
              {busy ? (close ? "Closing…" : "Stopping…") : close ? "Close it" : "Stop it"}
            </button>
            <button type="button" className="btn" disabled={busy} onClick={() => setAsking(false)}>
              {close ? "Keep it open" : "Keep it running"}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

/** The dashboard's first thing: the questions waiting for the human, each opening its ticket. */
export function Waiting({ items }: { items: Waiting[] }) {
  return (
    <section aria-labelledby="waiting-h" className="space-y-2">
      <h2 id="waiting-h" className="text-lg font-semibold">
        Waiting for you
      </h2>
      {items.length === 0 ? (
        <p className="text-sm text-muted">Nothing is waiting for you.</p>
      ) : (
        <ul className="space-y-2">
          {items.map((w) => (
            <li key={w.question} className="panel glow flex flex-wrap items-center justify-between gap-2 p-3" style={{ ["--glow" as string]: "var(--c-human)" }}>
              <div className="min-w-0">
                <a
                  href={pageHref(`/messages/${encodeURIComponent(w.ticket)}`)}
                  onClick={(e) => {
                    if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
                    e.preventDefault();
                    go(`/messages/${encodeURIComponent(w.ticket)}`);
                  }}
                  className="font-mono text-sm font-semibold"
                >
                  {w.ticket}
                </a>
                {w.title && <span className="ml-2 text-sm">{w.title}</span>}
                <p className="font-mono text-xs text-muted">{w.agent}</p>
              </div>
              <div className="flex items-center gap-2">
                {w.kind === "review" &&
                  (safeUrl(w.pull_request) ? (
                    <a href={safeUrl(w.pull_request)} target="_blank" rel="noopener noreferrer" className="text-sm">
                      {/\/pull\/(\d+)/.exec(w.pull_request ?? "")?.[1] ? `PR #${/\/pull\/(\d+)/.exec(w.pull_request ?? "")?.[1]}` : "pull request"} to review
                    </a>
                  ) : (
                    <span className="text-sm">review</span>
                  ))}
                <Badge kind="question">{w.waited === undefined ? "waiting" : `waiting ${formatWait(w.waited)}`}</Badge>
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
