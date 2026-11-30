/** The least time between two draws caused by new lines. */
const DATA_MS = 40;

// The flat fallback. Frames are watched while something moves: when, over the last FLAT_WINDOW_MS
// (and at least 8 frames), they come slower than FLAT_MEAN_MS on average (under about 28 fps),
// the graph draws flat: no glow, no particles, counts only. It tries motion again after a wait
// (which doubles each time it has to fall back again) once flat draws are cheap.
const FLAT_WINDOW_MS = 2500;
const FLAT_MEAN_MS = 36;
const RETRY_MS = 15_000;
const RETRY_MAX_MS = 240_000;
const ROOM_MS = 5;

// The graph on two canvases (open question 9 of the design): the scene, drawn when something
// changed, and a layer over it for what moves (messages, a change of state), drawn every frame
// while something moves. Nothing is drawn while the tab is hidden, and nothing moves with
// `prefers-reduced-motion` or when the page falls back to flat drawing. The same content is
// in the list beside it, which is what a keyboard or a screen reader uses.

import { useEffect, useRef, useState } from "react";
import { hit, walk, same, type GraphStore, type Selection } from "../graph.ts";
import { describe, drawMotion, drawGraph, warmSprites } from "../graphDraw.ts";
import { noteDraw, notePerf, perfOn } from "../perf.ts";

export function GraphCanvas({ graph, selected, onSelect }: { graph: GraphStore; selected?: Selection; onSelect: (s: Selection) => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const over = useRef<HTMLCanvasElement>(null);
  const [focus, setFocus] = useState<Selection | undefined>();
  const [said, setSaid] = useState("");
  const [cursor, setCursor] = useState(false);
  const live = useRef({ selected, focus });
  live.current = { selected, focus };
  const dirty = useRef(true);
  const data = useRef(false);
  const [flat, setFlat] = useState(false);
  const kickRef = useRef<() => void>(() => {});

  useEffect(() => {
    dirty.current = true;
  }, [selected, focus]);

  useEffect(() => {
    const el = canvas.current!;
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
    let isFlat = false;
    // Motion is on unless the system asks for none (and unless the page has fallen back to flat).
    const setMotion = () => {
      graph.animate = !reduce.matches && !isFlat;
      if (!graph.animate) graph.stopMotion();
      dirty.current = true;
      kickRef.current();
    };
    graph.animate = !reduce.matches;
    const ctx = el.getContext("2d")!;
    const ov = over.current!;
    const octx = ov.getContext("2d")!;
    let raf = 0;
    let lastDraw = 0;
    let dpr = 1;
    // Frame watch (see FLAT_WINDOW_MS) and the way back from flat.
    let frames: [number, number][] = [];
    let prevFrame = 0;
    let retryAt = 0;
    let retryWait = RETRY_MS;
    let flatCost = 0;
    let flatSince = 0;
    const goFlat = (t: number) => {
      isFlat = true;
      setFlat(true);
      frames = [];
      flatCost = 0;
      flatSince = t;
      retryAt = t + retryWait;
      retryWait = Math.min(RETRY_MAX_MS, retryWait * 2);
      setMotion();
    };
    const tryMotion = () => {
      isFlat = false;
      setFlat(false);
      frames = [];
      prevFrame = 0;
      setMotion();
    };
    const size = () => {
      const w = el.parentElement!.clientWidth;
      dpr = window.devicePixelRatio || 1;
      graph.setWidth(w);
      const h = graph.height;
      // Setting a canvas's size, even to what it is, reallocates and clears it: only when it changed.
      const pw = Math.round(w * dpr);
      const ph = Math.round(h * dpr);
      if (el.width !== pw || el.height !== ph || el.style.width !== `${w}px` || el.style.height !== `${h}px`) {
        el.style.width = `${w}px`;
        el.style.height = `${h}px`;
        el.width = pw;
        el.height = ph;
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ov.style.width = el.style.width;
        ov.style.height = el.style.height;
        ov.width = pw;
        ov.height = ph;
        octx.setTransform(dpr, 0, 0, dpr, 0, 0);
      }
      dirty.current = true;
    };
    // `flying`: something moves on the layer over the scene (messages, a change of state, an arrival).
    let flying = false;
    const frame = () => {
      raf = 0;
      if (document.hidden) return; // nothing is drawn while the tab is hidden
      const t = performance.now();
      // The scene: a change of the lines can wait for the next frame but one; a
      // selection, the keyboard's focus or a resize is drawn at once.
      if (dirty.current || (data.current && t - lastDraw >= DATA_MS)) {
        dirty.current = false;
        data.current = false;
        lastDraw = t;
        if (Math.round(graph.height * dpr) !== el.height) size();
        ctx.clearRect(0, 0, graph.width, graph.height);
        drawGraph(ctx, graph, live.current.selected, live.current.focus, graph.now(), dpr, graph.clock(), isFlat);
        const spent = performance.now() - t;
        if (perfOn) noteDraw(spent);
        if (isFlat && !reduce.matches) {
          // Room to come back: flat draws are cheap (a running mean of what they cost).
          flatCost = flatCost ? flatCost * 0.8 + spent * 0.2 : spent;
          if (t > retryAt && t - flatSince > 5000 && flatCost < ROOM_MS) tryMotion();
        }
      }
      // What moves.
      if (graph.animate && !isFlat && (graph.flights.length || graph.leaving.length || flying || graph.stirring)) {
        const r = drawMotion(octx, graph, graph.clock(), graph.width, graph.height, dpr);
        flying = r.moving;
        if (r.landed) dirty.current = true; // a refused message stopped: the scene draws its mark
      } else if (flying || !graph.animate) {
        octx.clearRect(0, 0, graph.width, graph.height);
        flying = false;
      }
      // Watch the frames of a run of motion (a gap in it, when nothing moved, isn't a missed frame).
      if (flying) {
        if (prevFrame && t - prevFrame < 200) frames.push([t, t - prevFrame]);
        prevFrame = t;
        const from = t - FLAT_WINDOW_MS;
        while (frames.length && frames[0][0] < from) frames.shift();
        if (!isFlat && frames.length >= 8 && frames[frames.length - 1][0] - frames[0][0] >= FLAT_WINDOW_MS * 0.8 && frames.reduce((a, f) => a + f[1], 0) / frames.length > FLAT_MEAN_MS) goFlat(t);
      } else prevFrame = 0;
      if (flying || dirty.current || data.current) raf = requestAnimationFrame(frame);
    };
    const kick = () => {
      if (!raf && !document.hidden) raf = requestAnimationFrame(frame);
    };
    kickRef.current = kick;
    reduce.addEventListener("change", setMotion);
    const off = graph.onChange(() => {
      notePerf(() => graph.lines, () => graph.nodes.size);
      data.current = true;
      kick();
    });
    const onVis = () => {
      if (document.hidden) {
        cancelAnimationFrame(raf);
        raf = 0;
      } else {
        dirty.current = true;
        kick();
      }
    };
    document.addEventListener("visibilitychange", onVis);
    const ro = new ResizeObserver(() => {
      size();
      kick();
    });
    ro.observe(el.parentElement!);
    // Windows of time slide: a count falls and a wait grows without any line arriving.
    const tick = setInterval(() => {
      data.current = true;
      kick();
    }, 5000);
    size();
    const unwarm = warmSprites(dpr);
    kick();
    return () => {
      unwarm();
      off();
      ro.disconnect();
      clearInterval(tick);
      document.removeEventListener("visibilitychange", onVis);
      cancelAnimationFrame(raf);
      reduce.removeEventListener("change", setMotion);
      graph.animate = true;
      graph.stopMotion();
    };
  }, [graph]);

  const at = (e: { clientX: number; clientY: number }) => {
    const r = canvas.current!.getBoundingClientRect();
    return hit(graph, e.clientX - r.left, e.clientY - r.top);
  };

  const move = (d: number) => {
    const all = walk(graph);
    if (all.length === 0) return;
    const cur = live.current.focus;
    const i = cur ? all.findIndex((s) => same(s, cur)) : -1;
    const next = all[(i + d + all.length) % all.length];
    setFocus(next);
    setSaid(describe(graph, next));
  };

  return (
    <div className="relative w-full">
      {flat && (
        <p role="status" className="mb-1 text-xs text-muted">
          Drawing is flat for now: the page is missing frames, so the glow and the travelling messages are off and the lines only count. It will come back when there is room.
        </p>
      )}
      <div className="relative">
      <canvas
        ref={canvas}
        tabIndex={0}
        role="application"
        aria-label="The graph, drawn. Arrow keys move between its nodes and Enter opens one. The list says the same, in text."
        className="block touch-manipulation rounded-lg border border-line bg-panel/60"
        style={{ cursor: cursor ? "pointer" : "default" }}
        onPointerMove={(e) => setCursor(!!at(e))}
        onClick={(e) => {
          const s = at(e);
          if (s) {
            setFocus(undefined);
            onSelect(s);
          }
        }}
        onFocus={() => {
          if (!live.current.focus) move(1);
        }}
        onBlur={() => setFocus(undefined)}
        onKeyDown={(e) => {
          if (e.key === "ArrowRight" || e.key === "ArrowDown") (e.preventDefault(), move(1));
          else if (e.key === "ArrowLeft" || e.key === "ArrowUp") (e.preventDefault(), move(-1));
          else if ((e.key === "Enter" || e.key === " ") && live.current.focus) (e.preventDefault(), onSelect(live.current.focus));
        }}
      />
      <canvas ref={over} aria-hidden="true" className="pointer-events-none absolute left-0 top-0 border border-transparent" />
      </div>
      <p className="sr-only" aria-live="polite">
        {said}
      </p>
    </div>
  );
}
