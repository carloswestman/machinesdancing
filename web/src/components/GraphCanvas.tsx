/** The least time between two draws caused by new lines. */
const DATA_MS = 40;

// The graph on one canvas (open question 9 of the design). The scene is drawn when something
// changed, in a requestAnimationFrame, and not at all while the tab is hidden. The same content is
// in the list beside it, which is what a keyboard or a screen reader uses.

import { useEffect, useRef, useState } from "react";
import { hit, walk, same, type GraphStore, type Selection } from "../graph.ts";
import { describe, drawGraph } from "../graphDraw.ts";
import { noteDraw, notePerf, perfOn } from "../perf.ts";

export function GraphCanvas({ graph, selected, onSelect }: { graph: GraphStore; selected?: Selection; onSelect: (s: Selection) => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [focus, setFocus] = useState<Selection | undefined>();
  const [said, setSaid] = useState("");
  const [cursor, setCursor] = useState(false);
  const live = useRef({ selected, focus });
  live.current = { selected, focus };
  const dirty = useRef(true);
  const data = useRef(false);

  useEffect(() => {
    dirty.current = true;
  }, [selected, focus]);

  useEffect(() => {
    const el = canvas.current!;
    const ctx = el.getContext("2d")!;
    let raf = 0;
    let lastDraw = 0;
    let dpr = 1;
    const size = () => {
      const w = el.parentElement!.clientWidth;
      dpr = window.devicePixelRatio || 1;
      graph.setWidth(w);
      const h = graph.height;
      el.style.width = `${w}px`;
      el.style.height = `${h}px`;
      el.width = Math.round(w * dpr);
      el.height = Math.round(h * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      dirty.current = true;
    };
    const frame = () => {
      raf = 0;
      if (document.hidden) return; // nothing is drawn while the tab is hidden
      const t = performance.now();
      // A change of the lines can wait for the next frame but one (there's no motion to keep up with);
      // a selection, the keyboard's focus or a resize is drawn at once.
      if (dirty.current || (data.current && t - lastDraw >= DATA_MS)) {
        dirty.current = false;
        data.current = false;
        lastDraw = t;
        if (Math.round(graph.height * dpr) !== el.height) size();
        ctx.clearRect(0, 0, graph.width, graph.height);
        drawGraph(ctx, graph, live.current.selected, live.current.focus, graph.now(), dpr);
        if (perfOn) noteDraw(performance.now() - t);
      }
      raf = requestAnimationFrame(frame);
    };
    const kick = () => {
      if (!raf && !document.hidden) raf = requestAnimationFrame(frame);
    };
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
    kick();
    return () => {
      off();
      ro.disconnect();
      clearInterval(tick);
      document.removeEventListener("visibilitychange", onVis);
      cancelAnimationFrame(raf);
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
      <p className="sr-only" aria-live="polite">
        {said}
      </p>
    </div>
  );
}
