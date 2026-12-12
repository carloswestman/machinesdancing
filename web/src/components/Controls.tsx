// The time bar's two menus: the speed pill and the day control (STYLE.md, "Controls"). Both open in
// the shared Popover and follow the menu-button pattern, so the keyboard does what a player's does.

import { useCallback, useEffect, useRef, useState } from "react";
import { Popover } from "./Popover.tsx";
import { SPEEDS, dayOf, type Speed } from "../timebar.ts";
import { MONDAY_FIRST, SPEED_MEANING, addMonths, dateLabel, dayLabel, moveDay, monthGrid, monthOf, monthTitle, normalDay, speedLabel, stepDay } from "../controls.ts";
import { cn } from "./ui.tsx";

/** The speed pill, `600×`; opens a menu of the speeds with what each means. */
/** `disabled`: live runs in real time, so the menu says 1× and stays shut until the graph is in the past. */
export function SpeedMenu({ speed, onPick, disabled = false }: { speed: Speed; onPick: (s: Speed) => void; disabled?: boolean }) {
  const [open, setOpen] = useState(false);
  const pill = useRef<HTMLButtonElement>(null);
  const items = useRef<(HTMLButtonElement | null)[]>([]);
  const [cursor, setCursor] = useState(0);
  const close = useCallback((refocus: boolean) => {
    setOpen(false);
    if (refocus) pill.current?.focus();
  }, []);
  const openAt = (i: number) => {
    setCursor(i);
    setOpen(true);
  };
  useEffect(() => {
    if (open) items.current[cursor]?.focus();
  }, [open, cursor]);
  const move = (e: React.KeyboardEvent, i: number) => {
    const n = SPEEDS.length;
    const to = e.key === "ArrowDown" ? (i + 1) % n : e.key === "ArrowUp" ? (i + n - 1) % n : e.key === "Home" ? 0 : e.key === "End" ? n - 1 : undefined;
    if (to === undefined) return;
    e.preventDefault();
    setCursor(to);
  };
  return (
    <>
      <button
        ref={pill}
        type="button"
        className="ctl shrink-0 font-mono tabular-nums"
        aria-haspopup="menu"
        disabled={disabled}
        aria-expanded={open}
        aria-label={`Speed, ${speedLabel(speed)}, ${SPEED_MEANING[speed]}`}
        onClick={() => (open ? close(false) : openAt(SPEEDS.indexOf(speed)))}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            openAt(e.key === "ArrowUp" ? SPEEDS.length - 1 : Math.max(0, SPEEDS.indexOf(speed)));
          }
        }}
      >
        {speedLabel(speed)}
        <span aria-hidden className="text-[10px] text-muted">▾</span>
      </button>
      <Popover open={open} onClose={close} trigger={pill} role="menu" label="Speed">
        {SPEEDS.map((x, i) => (
          <button
            key={x}
            ref={(el) => {
              items.current[i] = el;
            }}
            type="button"
            role="menuitemradio"
            aria-checked={x === speed}
            tabIndex={i === cursor ? 0 : -1}
            className="pop-item"
            onKeyDown={(e) => move(e, i)}
            onClick={() => {
              onPick(x);
              close(true);
            }}
          >
            <span aria-hidden className={cn("w-3 text-active", x !== speed && "invisible")}>✓</span>
            <span className="w-14 font-mono tabular-nums">{speedLabel(x)}</span>
            <span className="text-muted">{SPEED_MEANING[x]}</span>
          </button>
        ))}
      </Popover>
    </>
  );
}

/** `‹  Mon 30 Nov  ›`: arrows step a day; the label opens a month calendar. `day` is undefined for the last 24 hours. */
export function DayControl({ day, wall, onPick }: { day: string | undefined; wall: number; onPick: (day: string | undefined) => void }) {
  const [open, setOpen] = useState(false);
  const label = useRef<HTMLButtonElement>(null);
  const today = dayOf(wall);
  const chosen = normalDay(day, wall);
  const close = useCallback((refocus: boolean) => {
    setOpen(false);
    if (refocus) label.current?.focus();
  }, []);
  const [focus, setFocus] = useState(chosen ?? today);
  const grid = useRef<HTMLDivElement>(null);
  const pick = (d: string | undefined) => {
    onPick(normalDay(d, wall));
    close(true);
  };
  useEffect(() => {
    if (open) grid.current?.querySelector<HTMLButtonElement>(`[data-day="${focus}"]`)?.focus();
  }, [open, focus]);
  const opened = () => {
    setFocus(chosen ?? today);
    setOpen(true);
  };
  return (
    <div role="group" aria-label="Day" className="flex items-center gap-1">
      <button type="button" className="ctl w-8 px-0" aria-label="Previous day" onClick={() => onPick(stepDay(day, -1, wall))}>
        <span aria-hidden>‹</span>
      </button>
      <button
        ref={label}
        type="button"
        className="ctl min-w-[8.5rem] tabular-nums"
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => (open ? close(false) : opened())}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") {
            e.preventDefault();
            opened();
          }
        }}
      >
        {dayLabel(chosen, wall)}
      </button>
      <button type="button" className="ctl w-8 px-0" aria-label="Next day" disabled={chosen === undefined} onClick={() => onPick(stepDay(day, 1, wall))}>
        <span aria-hidden>›</span>
      </button>
      <Popover open={open} onClose={close} trigger={label} role="dialog" label="Pick a day" align="end">
        <div className="w-[15.5rem] p-1">
          <button type="button" className="pop-item" aria-pressed={chosen === undefined} onClick={() => pick(undefined)}>
            <span aria-hidden className={cn("w-3 text-active", chosen !== undefined && "invisible")}>✓</span>
            Last 24 hours
          </button>
          <div className="my-1 flex items-center justify-between">
            <button type="button" className="ctl w-8 px-0" aria-label="Previous month" onClick={() => setFocus((f) => addMonths(f, -1))}>
              <span aria-hidden>‹</span>
            </button>
            <span aria-live="polite" className="font-semibold">
              {monthTitle(focus)}
            </span>
            <button type="button" className="ctl w-8 px-0" aria-label="Next month" disabled={monthOf(focus) >= monthOf(today)} onClick={() => setFocus((f) => moveDay(f, "PageDown", wall) ?? f)}>
              <span aria-hidden>›</span>
            </button>
          </div>
          <div ref={grid} role="grid" aria-label={monthTitle(focus)}>
            <div role="row" className="grid grid-cols-7 text-center text-xs text-muted">
              {MONDAY_FIRST.map((w) => (
                <span key={w} role="columnheader" className="py-0.5">
                  {w.slice(0, 2)}
                </span>
              ))}
            </div>
            {monthGrid(focus).map((week, i) => (
              <div key={i} role="row" className="grid grid-cols-7">
                {week.map((d, j) =>
                  d === null ? (
                    <span key={j} role="gridcell" />
                  ) : (
                    <span key={d} role="gridcell" className="flex justify-center">
                      <button
                        type="button"
                        data-day={d}
                        disabled={d > today}
                        aria-label={dateLabel(d, wall)}
                        aria-pressed={d === chosen}
                        aria-current={d === today ? "date" : undefined}
                        tabIndex={d === focus ? 0 : -1}
                        className={cn(
                          "pop-item h-8 w-8 justify-center px-0 tabular-nums",
                          d === chosen && "border border-active text-active",
                          d === today && d !== chosen && "font-bold underline decoration-active underline-offset-4",
                        )}
                        onClick={() => pick(d)}
                        onKeyDown={(e) => {
                          const to = moveDay(d, e.key, wall);
                          if (to === undefined) return;
                          e.preventDefault();
                          setFocus(to);
                        }}
                      >
                        {Number(d.slice(8))}
                      </button>
                    </span>
                  ),
                )}
              </div>
            ))}
          </div>
        </div>
      </Popover>
    </div>
  );
}
