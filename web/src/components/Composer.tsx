import { useEffect, useRef, type ReactNode, type Ref } from "react";
import type { ApiError } from "../model.ts";
import { WriteError } from "./Actions.tsx";
import { GrowingText, cn } from "./ui.tsx";

/** A touch device types with an on-screen keyboard, where Enter is a new line and the button sends. */
function touch(): boolean {
  return typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia("(pointer: coarse)").matches;
}

/**
 * The one box where the human sends a message: a line that grows with the text (up to about 8 lines,
 * then it scrolls), the small button on that line, and errors under it. Enter sends, Shift+Enter is a
 * new line, Ctrl/⌘+Enter sends too. `leading` (an agent picker) sits left of the box.
 */
export function Composer({
  id,
  label,
  placeholder,
  value,
  onChange,
  onSend,
  action,
  busyAction,
  busy = false,
  disabled = false,
  canSend,
  error,
  leading,
  maxLength,
  areaRef,
  className,
  formLabel,
}: {
  id: string;
  label: string;
  placeholder: string;
  value: string;
  onChange: (t: string) => void;
  onSend: () => void;
  action: string;
  busyAction: string;
  busy?: boolean;
  disabled?: boolean;
  canSend: boolean;
  error?: ApiError;
  leading?: ReactNode;
  maxLength?: number;
  areaRef?: Ref<HTMLTextAreaElement>;
  className?: string;
  formLabel?: string;
}) {
  const off = busy || disabled;
  // A disabled textarea loses focus: it comes back once the message is sent.
  const refocus = useRef(false);
  const own = useRef<HTMLTextAreaElement | null>(null);
  useEffect(() => {
    if (busy) refocus.current = true;
    else if (refocus.current) {
      refocus.current = false;
      own.current?.focus();
    }
  }, [busy]);
  return (
    <form
      className={cn("mt-2 space-y-2", className)}
      aria-label={formLabel}
      data-composer=""
      onSubmit={(e) => {
        e.preventDefault();
        if (canSend && !off) onSend();
      }}
    >
      <div className="flex items-end gap-2">
        {leading}
        <label htmlFor={id} className="sr-only">
          {label}
        </label>
        <GrowingText
          id={id}
          ref={(el) => {
            own.current = el;
            if (typeof areaRef === "function") areaRef(el);
            else if (areaRef) (areaRef as { current: HTMLTextAreaElement | null }).current = el;
          }}
          className="block max-h-44 min-w-0 flex-1 resize-none overflow-y-auto rounded-md border border-line bg-raised px-2 py-1 text-sm leading-5 text-fg"
          rows={1}
          placeholder={placeholder}
          maxLength={maxLength}
          value={value}
          disabled={off}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
            if (e.metaKey || e.ctrlKey || (!e.shiftKey && !touch())) {
              e.preventDefault();
              if (canSend && !off) onSend();
            }
          }}
        />
        <button type="submit" className="btn shrink-0 !py-1 text-xs" disabled={!canSend || off}>
          {busy ? busyAction : action}
        </button>
      </div>
      {error && <WriteError error={error} />}
    </form>
  );
}
