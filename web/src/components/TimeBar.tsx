// The time bar under the graph: the page is live, and the bar goes back to any moment in the last
// 24 hours (or a day picked) and plays from there. Its right end is Live. Everything it does is also
// on the keyboard: arrows step, Home and End jump, and the marks are a list of buttons beside it.

import { useEffect, useMemo, useRef, useState } from "react";
import { useNow, type TimeApi } from "../hooks.ts";
import { DayControl, SpeedMenu } from "./Controls.tsx";
import { MEANING, Notice, cn } from "./ui.tsx";
import { areaPath, trendOf, STEP_MS as TREND_STEP } from "../trend.ts";
import { MARK_LEAD_MS, group, hourLabels, playheadFrac, stamp, windowOf, type Group } from "../timebar.ts";

const STEP_MS = 60_000;
const BIG_STEP_MS = 10 * 60_000;
const HOUR_STEP_MS = 3600_000;
/** A click within this many pixels of a mark is on the mark. */
const REACH = 7;

/** `attached`: it sits against the bottom edge of the graph's frame, like a video player's controls: the same place live and in a replay, and always the same height. */
export function TimeBar({ time, attached = false }: { time: TimeApi; attached?: boolean }) {
  const { state: s, marks } = time;
  const wall = useNow(1000);
  const { start, end } = windowOf(s.view, wall);
  const span = Math.max(1, end - start);
  const track = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(600);
  useEffect(() => {
    const el = track.current;
    if (!el) return;
    const on = () => setWidth(el.clientWidth || 600);
    on();
    const ro = new ResizeObserver(on);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  // The trend is made again when the minute, the width or the count changes (not every second of the clock).
  const minute = Math.floor(start / TREND_STEP);
  const trend = useMemo(() => trendOf(time.trend, minute * TREND_STEP, minute * TREND_STEP + span, width), [time.trend, minute, span, width]);
  const trendHeight = 48;
  const d = useMemo(() => areaPath(trend, width, trendHeight), [trend, width]);
  const headRef = useRef<HTMLSpanElement>(null);
  const clipRef = useRef<SVGRectElement>(null);
  const hereFrac = s.live ? 1 : Math.min(1, Math.max(0, (s.at - start) / span));
  // While playing, the playhead (and the trend before it) is moved on every frame from the playback
  // clock: a transform and an attribute on two elements, no render. Not tied to prefers-reduced-motion:
  // where it is, is information.
  useEffect(() => {
    const play = s.play;
    if (!play || s.live) return;
    let raf = 0;
    const frame = () => {
      const f = playheadFrac(play, performance.now(), start, span);
      if (headRef.current) headRef.current.style.transform = `translateX(${f * width}px) translateX(-50%)`;
      if (clipRef.current) clipRef.current.setAttribute("width", String(f * width));
      raf = requestAnimationFrame(frame);
    };
    frame();
    return () => cancelAnimationFrame(raf);
  }, [s.play, s.live, start, span, width]);
  const drag = useRef<{ x: number; moved: boolean } | undefined>(undefined);
  const pos = (at: number) => `${Math.min(100, Math.max(0, ((at - start) / span) * 100))}%`;
  const viewingToday = !s.view.day;
  const at = (clientX: number) => {
    const r = track.current!.getBoundingClientRect();
    return start + Math.min(1, Math.max(0, (clientX - r.left) / Math.max(1, r.width))) * span;
  };
  /** The mark under a pointer, if one is within REACH pixels. */
  const groups = group(marks, start, span, width);
  const markAt = (clientX: number): Group | undefined => {
    const r = track.current!.getBoundingClientRect();
    let best: Group | undefined;
    let bestD = REACH;
    for (const m of groups) {
      const d = Math.abs(r.left + ((m.first - start) / span) * r.width - clientX);
      if (d <= bestD) [best, bestD] = [m, d];
    }
    return best;
  };
  const here = s.live ? wall : s.at;
  const key = (e: React.KeyboardEvent) => {
    const step = e.shiftKey ? BIG_STEP_MS : STEP_MS;
    let to: number | undefined;
    if (e.key === "ArrowLeft" || e.key === "ArrowDown") to = here - step;
    else if (e.key === "ArrowRight" || e.key === "ArrowUp") to = here + step;
    else if (e.key === "PageDown") to = here - HOUR_STEP_MS;
    else if (e.key === "PageUp") to = here + HOUR_STEP_MS;
    else if (e.key === "Home") to = start;
    else if (e.key === "End") to = end;
    if (to === undefined) return;
    e.preventDefault();
    if (s.live && to >= wall - 1000) return;
    // A step keeps playing if it was playing (and from live, plays on from there); paused, it stays paused.
    time.seek(Math.max(start, Math.min(end, to)), s.live || s.playing);
  };
  const byDay = s.view.day;
  const sorted = [...marks].reverse();
  return (
    <section data-steady="timebar" aria-labelledby="bar-h" className={cn("panel min-w-0 p-3", attached && "!rounded-t-none")}>
      <h2 id="bar-h" className="sr-only">
        Time
      </h2>
      <span role="status" className="sr-only">
        {s.live ? "Live" : "Not live"}
      </span>
      <div className="flex min-w-0 items-stretch gap-2">
        <div
          ref={track}
          role="slider"
          tabIndex={0}
          aria-label={byDay ? `Time on ${byDay}` : "Time, the last 24 hours"}
          aria-valuemin={start}
          aria-valuemax={end}
          aria-valuenow={Math.round(Math.min(end, Math.max(start, here)))}
          aria-valuetext={s.live ? "Live" : `${stamp(s.at)}, not live`}
          aria-orientation="horizontal"
          onKeyDown={key}
          onPointerDown={(e) => {
            if (e.button !== 0) return;
            e.currentTarget.setPointerCapture(e.pointerId);
            drag.current = { x: e.clientX, moved: false };
            e.currentTarget.focus();
          }}
          onPointerMove={(e) => {
            const d = drag.current;
            if (!d) return;
            if (!d.moved && Math.abs(e.clientX - d.x) < 3) return;
            d.moved = true;
            const to = at(e.clientX);
            if (to >= wall - 1000) return;
            time.scrub(to);
          }}
          onPointerUp={(e) => {
            const d = drag.current;
            drag.current = undefined;
            if (!d) return;
            const m = d.moved ? undefined : markAt(e.clientX);
            const to = m ? m.first - MARK_LEAD_MS : at(e.clientX);
            // The right end is Live (in the 24 hours; a day picked ends where it ends).
            if (viewingToday && to >= end - span * 0.004) return time.goLive();
            time.seek(to);
          }}
          onPointerCancel={() => {
            drag.current = undefined;
          }}
          className="relative h-12 min-w-0 flex-1 overflow-hidden cursor-pointer touch-none select-none rounded border border-line bg-void outline-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-active"
        >
          {d && (
            // Under everything: a neutral tone at low opacity, the part before the playhead a little stronger. No motion.
            <svg aria-hidden data-trend className="pointer-events-none absolute inset-0 h-full w-full text-muted" viewBox={`0 0 ${width} ${trendHeight}`} preserveAspectRatio="none">
              <defs>
                <clipPath id="trend-before">
                  <rect ref={clipRef} x="0" y="0" width={hereFrac * width} height={trendHeight} />
                </clipPath>
              </defs>
              <path d={d} fill="currentColor" opacity="0.14" />
              <path d={d} fill="currentColor" opacity="0.14" clipPath="url(#trend-before)" />
            </svg>
          )}
          <div aria-hidden className="absolute inset-x-0 top-1/2 h-px bg-line" />
          {groups.map((m, i) => {
            const meaning = MEANING[m.kind];
            return (
              <span key={i} aria-hidden className={cn("absolute top-0.5 -translate-x-1/2 whitespace-nowrap text-xs font-bold leading-none", meaning.text)} style={{ left: pos(m.first) }}>
                {meaning.glyph}
                {m.count > 1 && <span className="ml-px text-[11px]">{m.count}</span>}
              </span>
            );
          })}
          {hourLabels(start, end).map((h) => (
            <span key={h.at} aria-hidden className="absolute bottom-0 -translate-x-1/2 text-[11px] leading-none text-muted" style={{ left: pos(h.at) }}>
              <span className="absolute -top-1.5 left-1/2 h-1 w-px bg-line" />
              {h.text}
            </span>
          ))}
          {!s.live && (
            <span ref={headRef} aria-hidden className="absolute inset-y-0 left-0 w-0.5 bg-fg" style={{ transform: `translateX(${hereFrac * width}px) translateX(-50%)` }}>
              <span className="absolute -left-1 bottom-0 h-2 w-2.5 rounded-full bg-fg" />
            </span>
          )}
        </div>
      </div>
      {/* Always this tall, live or not, so nothing moves when the bar changes what it offers. */}
      <div className="mt-2 flex h-9 min-w-0 items-center gap-2 overflow-x-auto overflow-y-hidden">
        {!s.live && (
          <>
            <button type="button" className="ctl shrink-0" aria-label={s.playing ? "Pause" : "Play"} onClick={s.playing ? time.pause : time.play} disabled={s.busy && !s.playing}>
              <span aria-hidden className="inline-block w-6 text-center">
                {s.playing ? "❚❚" : "▶"}
              </span>
            </button>
            <SpeedMenu speed={s.speed} onPick={time.setSpeed} />
          </>
        )}
        <span className={cn("ml-auto shrink-0 whitespace-nowrap font-mono text-xs", s.live ? "text-muted" : "text-human")} aria-live="off">
          {s.live ? (viewingToday ? "Drag the bar to go back" : stamp(end).slice(5, 16)) : <>
              <span className="sr-only">{stamp(s.at)}</span>
              <span aria-hidden className="sm:hidden">◷ {stamp(s.at).slice(11, 19)}</span>
              <span aria-hidden className="hidden sm:inline">◷ {stamp(s.at)}</span>
            </>}
        </span>
        {viewingToday ? (
          <button type="button" className={cn("ctl shrink-0 font-semibold", s.live ? "text-active" : "")} aria-pressed={s.live} onClick={time.goLive}>
            <span aria-hidden className={s.live ? "pulse" : undefined}>●</span> Live
          </button>
        ) : (
          !s.live && (
            <button type="button" className="ctl shrink-0" onClick={time.goLive}>
              Go live
            </button>
          )
        )}
      </div>
      <div className="mt-2 space-y-2">
      {trend.peak > 0 && <p className="text-xs text-muted">Up to {trend.peak} {trend.peak === 1 ? "agent" : "agents"} at once.</p>}
      {/* The "not live" notice: its place is always here, so it comes and goes without moving anything or covering a control. */}
      <p className="grid text-xs text-muted" aria-live="off">
        {[s.live ? "" : `Not live: the graph is at ${stamp(s.at)}${s.playing ? `, playing at ${s.speed}×` : ", paused"}.`, "Not live: the graph is at 0000-00-00 00:00:00 UTC, playing at 14400×."].map((text, i) => (
          <span key={i} className="[grid-area:1/1]" {...(i ? { "aria-hidden": true, style: { visibility: "hidden" } } : { title: "The graph, its list, its panel and the feed on the graph page show that moment; the Tickets page, Now, Finished and the dashboard are the instance as it is now." })}>
            {i === 0 && !s.live && <strong className="text-fg">Not live</strong>}
            {i === 0 ? text.replace(/^Not live/, "") : text}
          </span>
        ))}
      </p>
      {/* Both wordings share one cell, so it is as tall as the longer one and nothing moves when the view changes between a day and today. */}
      <p className="grid text-xs text-muted">
        {[byDay ? `The day ${byDay} (UTC).` : "The last 24 hours (UTC).", "The day 0000-00-00 (UTC)."].map((head, i) => (
          <span key={i} className="[grid-area:1/1]" {...(i ? { "aria-hidden": true, style: { visibility: "hidden" } } : {})}>
            {head} Click or drag to go to a moment and watch from there; arrows step a minute (Shift: ten), Page Up and Down an hour, Home the start, End {i === 0 && viewingToday ? "live" : "the end"}.
          </span>
        ))}
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <div className="ml-auto">
          <DayControl day={byDay} wall={wall} onPick={(day) => time.setView({ day })} />
        </div>
      </div>
      {s.busy && <p className="text-xs text-muted">Going to the moment…</p>}
      {s.error && (
        <Notice kind="refused" title={s.error}>
          The graph still shows what it showed. Pick another moment, or go live.
        </Notice>
      )}
      {byDay && marks.length === 0 && <p className="text-xs text-muted">Nothing is marked on this day (no question, block or refusal), or nothing was recorded.</p>}
      <details className="text-sm">
        <summary className="cursor-pointer text-muted">Marks on the bar ({marks.length}): questions, blocks and refusals</summary>
        {/* In here, not in the page's flow: a line that comes and goes with live would move what is below the bar. */}
        {s.note && <p className="mt-1 text-xs text-muted">{s.note}.</p>}
        {marks.length === 0 ? (
          <p className="mt-1 text-xs text-muted">None in this stretch.</p>
        ) : (
          <ul className="mt-1 max-h-48 space-y-0.5 overflow-auto" aria-label="Marks">
            {sorted.slice(0, 300).map((m, i) => {
              const meaning = MEANING[m.kind];
              return (
                <li key={i}>
                  <button type="button" className="flex w-full min-w-0 items-baseline gap-2 rounded px-1 py-0.5 text-left hover:bg-line/40" onClick={() => time.seek(m.at - MARK_LEAD_MS)}>
                    <span className={cn("shrink-0 font-semibold", meaning.text)}>
                      <span aria-hidden>{meaning.glyph} </span>
                      {meaning.label}
                    </span>
                    <span className="shrink-0 font-mono text-xs text-muted">{stamp(m.at).slice(5, 19)}</span>
                    {m.ticket && <span className="shrink-0 font-mono text-xs">{m.ticket}</span>}
                    <span className="min-w-0 truncate text-xs text-muted">{m.text}</span>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </details>
      </div>
    </section>
  );
}
