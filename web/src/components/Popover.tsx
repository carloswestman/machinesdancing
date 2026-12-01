// The popover both time-bar menus share (STYLE.md, "Controls"): the `raised` surface, a `line`
// border, rounded, a soft shadow. It opens above its trigger, over the bar, in a portal so the
// bar's own overflow can't cut it. Esc closes it and gives focus back to the trigger; a press
// outside closes it.

import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";

export function Popover({
  open,
  onClose,
  trigger,
  role,
  label,
  align = "start",
  children,
}: {
  open: boolean;
  /** `refocus`: give focus back to the trigger (Esc, a pick); not for a press elsewhere. */
  onClose: (refocus: boolean) => void;
  trigger: RefObject<HTMLElement | null>;
  role: "menu" | "dialog";
  label: string;
  align?: "start" | "end";
  children: ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; bottom: number } | undefined>();
  useLayoutEffect(() => {
    if (!open) return setPos(undefined);
    const place = () => {
      const r = trigger.current?.getBoundingClientRect();
      if (!r) return;
      const w = box.current?.offsetWidth ?? 0;
      const want = align === "end" ? r.right - w : r.left;
      setPos({ left: Math.max(8, Math.min(want, window.innerWidth - w - 8)), bottom: window.innerHeight - r.top + 6 });
    };
    place();
    window.addEventListener("resize", place);
    // It is fixed where the trigger was: when the page scrolls the trigger moves, so the menu closes, as a player's does.
    const scroll = (e: Event) => {
      if (box.current?.contains(e.target as Node)) return;
      onClose(false);
    };
    window.addEventListener("scroll", scroll, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", scroll, true);
    };
  }, [open, trigger, align, onClose]);
  useEffect(() => {
    if (!open) return;
    const down = (e: Event) => {
      const t = e.target as Node;
      if (box.current?.contains(t) || trigger.current?.contains(t)) return;
      onClose(false);
    };
    document.addEventListener("pointerdown", down);
    return () => document.removeEventListener("pointerdown", down);
  }, [open, onClose, trigger]);
  if (!open) return null;
  return createPortal(
    <div
      ref={box}
      role={role}
      aria-label={label}
      className="popover fixed z-50 max-w-[calc(100vw-16px)] p-1"
      style={{ left: pos?.left ?? 0, bottom: pos?.bottom ?? 0, opacity: pos ? undefined : 0 }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          onClose(true);
        } else if (e.key === "Tab") onClose(true);
      }}
    >
      {children}
    </div>,
    document.body,
  );
}
