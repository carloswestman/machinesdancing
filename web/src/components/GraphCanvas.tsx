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
/** Between 57 and 28 fps the trails and the pulse are dropped (they come back after LITE_RETRY_MS); under 28 the graph draws flat. */
const LITE_MEAN_MS = 17.5;
const LITE_RETRY_MS = 30_000;

// The graph on two canvases (open question 9 of the design), in a frame whose size is the
// window's and never the agents': the scene, drawn when something changed (or the camera moves),
// and a layer over it for what moves (messages and their trails, a change of state, the pulse of
// what needs the human), drawn every frame while something moves. The camera (camera.ts) pans and
// zooms inside the frame. Nothing is drawn while the tab is hidden, and nothing moves with
// `prefers-reduced-motion` (the camera jumps) or when the page falls back to flat drawing. The
// same content is in the list beside it, which is what a keyboard or a screen reader uses.

/** The frame's height: the window's, between a floor and a ceiling. */
export const FRAME_HEIGHT = "clamp(420px, 62vh, 760px)";

import { useEffect, useRef, useState } from "react";
import { agentRect, hit, hubRect, walk, same, type GraphStore, type Hub, type Rect, type Selection } from "../graph.ts";
import { DRAG_PX, EASE_MS, FOLLOW_MS, KEY_EASE_MS, bounds, clampCam, fitTarget, focusPoint, hidden, reveal, seen, toScreen, toWorld, zoomAt, type Cam, type Side } from "../camera.ts";
import { describe, drawMotion, drawGraph, warmSprites } from "../graphDraw.ts";
import { noteDraw, notePerf, perfOn } from "../perf.ts";
import { cn } from "./ui.tsx";

const SIDES: Side[] = ["above", "below", "left", "right"];
const NONE = { above: 0, below: 0, left: 0, right: 0 };
/** The least time between two updates of what the frame says about the camera, and between two frames of a pulse alone (ms). */
const UI_MS = 120;
const PULSE_MS = 50;
const KEY_PAN = 80;
const ZOOM_STEP = 1.25;

export function GraphCanvas({ graph, selected, onSelect, attached = false }: { graph: GraphStore; selected?: Selection; onSelect: (s: Selection) => void; /** The time bar is under it, as a player's controls. */ attached?: boolean }) {
  const frameEl = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const over = useRef<HTMLCanvasElement>(null);
  const [focus, setFocus] = useState<Selection | undefined>();
  const [said, setSaid] = useState("");
  const [cursor, setCursor] = useState<"default" | "pointer" | "grab" | "grabbing">("grab");
  const live = useRef({ selected, focus });
  live.current = { selected, focus };
  const dirty = useRef(true);
  const data = useRef(false);
  const [flat, setFlat] = useState(false);
  const [lite, setLite] = useState(false);
  const [zoom, setZoom] = useState(100);
  const [following, setFollowing] = useState(false);
  const [more, setMore] = useState(NONE);
  const kickRef = useRef<() => void>(() => {});
  /** What the controls and the keys do to the camera (set by the effect, which owns the frame loop). */
  const act = useRef({
    fit: () => {},
    follow: () => {},
    zoomBy: (_f: number) => {},
    pan: (_dx: number, _dy: number) => {},
    goTo: (_r: Rect, _centre: boolean) => {},
    toward: (_s: Side) => {},
  });

  useEffect(() => {
    dirty.current = true;
  }, [selected, focus]);

  useEffect(() => {
    const el = canvas.current!;
    const fr = frameEl.current!;
    const cam = graph.camera;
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
      graph.lite = false;
      setLite(false);
      setFlat(false);
      frames = [];
      prevFrame = 0;
      setMotion();
    };
    const size = () => {
      const w = fr.clientWidth;
      const h = fr.clientHeight;
      dpr = window.devicePixelRatio || 1;
      graph.setView(w, h);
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
      fitDirty = true;
      dirty.current = true;
    };

    // The camera. In `fit` mode it keeps the content in the frame as it grows; Follow looks at
    // where lines are landing now and then, and moves only when that is out of the middle of the frame.
    let fitDirty = true;
    let lastStructure = -1;
    let followDue = false;
    let first = true;
    let stuck: { x: number; y: number } | undefined;
    const followNow = () => cam.follows(graph.replay);
    const retarget = () => {
      const v = graph.view;
      const t = graph.clock();
      const animate = graph.animate && !first;
      const follow = followNow();
      const f = follow ? focusPoint(graph) : undefined;
      const mid = (p: { x: number; y: number }) => {
        const s = toScreen(cam.target, p.x, p.y);
        return s.x > v.w * 0.2 && s.x < v.w * 0.8 && s.y > v.h * 0.2 && s.y < v.h * 0.8;
      };
      if (cam.mode === "fit") {
        if (f && !mid(f)) stuck = f;
        if (!follow) stuck = undefined;
        cam.ease(fitTarget(graph, v, stuck), t, animate, EASE_MS);
      } else if (f && !mid(f)) {
        const k = cam.target.k;
        cam.ease(clampCam({ k, x: f.x - v.w / 2 / k, y: f.y - v.h / 2 / k }, bounds(graph), v), t, animate, EASE_MS, true);
      }
      first = false;
    };
    /** The human, or a jump, moved the camera to `to`: it stays there and Follow goes off. */
    const takeOver = (to: Cam, ms: number) => {
      cam.mode = "free";
      cam.userFollow = false;
      cam.ease(clampCam(to, bounds(graph), graph.view), graph.clock(), graph.animate, ms);
      cam.byHuman = true;
      dirty.current = true;
      kick();
    };
    act.current = {
      fit: () => {
        cam.mode = "fit";
        cam.userFollow = undefined;
        stuck = undefined;
        fitDirty = true;
        kick();
      },
      follow: () => {
        cam.userFollow = !followNow();
        stuck = undefined;
        followDue = true;
        dirty.current = true;
        kick();
      },
      zoomBy: (f) => {
        const v = graph.view;
        takeOver(zoomAt(cam.target, cam.target.k * f, v.w / 2, v.h / 2), KEY_EASE_MS);
      },
      pan: (dx, dy) => {
        const c = cam.target;
        takeOver({ ...c, x: c.x + dx / c.k, y: c.y + dy / c.k }, KEY_EASE_MS);
      },
      goTo: (r, centred) => {
        const v = graph.view;
        const c = cam.target;
        takeOver(centred ? { ...c, x: r.x + r.w / 2 - v.w / 2 / c.k, y: r.y + r.h / 2 - v.h / 2 / c.k } : reveal(c, r, v), EASE_MS);
      },
      toward: (side) => {
        const n = hidden(graph, cam.target, graph.view)[side].first;
        if (n) act.current.goTo(agentRect(n), true);
      },
    };

    // `flying`: something moves on the layer over the scene (messages, a change of state, an arrival).
    let flying = false;
    let pulsing = false;
    let moreKey = "";
    let lastUi = 0;
    let uiTimer: ReturnType<typeof setTimeout> | undefined;
    /** What the frame says about the camera: the zoom, Follow, and the agents beyond its edges. */
    const ui = (t: number) => {
      lastUi = t;
      setZoom(Math.round(cam.c.k * 100));
      setFollowing(followNow());
      const h = hidden(graph, cam.c, graph.view);
      const key = SIDES.map((x) => h[x].count).join(",");
      if (key !== moreKey) {
        moreKey = key;
        setMore({ above: h.above.count, below: h.below.count, left: h.left.count, right: h.right.count });
      }
    };
    let lastPulse = 0;
    let liteAt = 0;
    let wasPlacing = false;
    const frame = () => {
      raf = 0;
      if (document.hidden) return; // nothing is drawn while the tab is hidden
      const t = performance.now();
      if (graph.structure !== lastStructure || fitDirty) {
        lastStructure = graph.structure;
        fitDirty = false;
        retarget();
      }
      if (followDue) {
        followDue = false;
        retarget();
      }
      const camMoved = cam.step(graph.clock(), graph.view);
      // Fit's and Follow's moves (and agents easing to new places) are drawn with the lines' changes, at 25 a second at most,
      // and once more when they arrive; the human's at every frame.
      const placing = graph.stepMoves(graph.clock());
      if (camMoved || placing) {
        if (cam.byHuman && !placing) dirty.current = true;
        else if ((!cam.moving && !placing) || !graph.animate) dirty.current = true;
        else data.current = true;
      } else if (wasPlacing) dirty.current = true;
      wasPlacing = placing;
      // The scene: a change of the lines can wait for the next frame but one; a
      // selection, the keyboard's focus, the camera or a resize is drawn at once.
      if (dirty.current || (data.current && t - lastDraw >= DATA_MS)) {
        dirty.current = false;
        data.current = false;
        lastDraw = t;
        ctx.clearRect(0, 0, graph.view.w, graph.view.h);
        drawGraph(ctx, graph, live.current.selected, live.current.focus, graph.now(), dpr, graph.clock(), isFlat);
        const spent = performance.now() - t;
        if (perfOn) noteDraw(spent);
        if (isFlat && !reduce.matches) {
          // Room to come back: flat draws are cheap (a running mean of what they cost).
          flatCost = flatCost ? flatCost * 0.8 + spent * 0.2 : spent;
          if (t > retryAt && t - flatSince > 5000 && flatCost < ROOM_MS) tryMotion();
        }
        // What the frame says about the camera (see `ui`), now and then, not on every frame of a move.
        if (t - lastUi >= UI_MS) ui(t);
        else if (!uiTimer) uiTimer = setTimeout(() => ((uiTimer = undefined), ui(performance.now())), UI_MS);
      }
      // What moves.
      const wantsOverlay = graph.animate && !isFlat;
      // A pulse alone is slow: it is drawn at 20 frames a second at most.
      const pulseOnly = pulsing && !flying && !camMoved && !graph.flights.length && !graph.leaving.length && !graph.stirring;
      if (pulseOnly && t - lastPulse < PULSE_MS) {
        if (!dirty.current) {
          raf = requestAnimationFrame(frame);
          return;
        }
      } else if (wantsOverlay && (graph.flights.length || graph.leaving.length || flying || pulsing || graph.stirring || (!graph.lite && graph.needs().size) || camMoved)) {
        lastPulse = t;
        const r = drawMotion(octx, graph, graph.clock(), graph.view.w, graph.view.h, dpr);
        flying = r.moving;
        pulsing = r.pulsing;
        if (r.landed) dirty.current = true; // a refused message stopped: the scene draws its mark
      } else if (flying || pulsing || !graph.animate || isFlat) {
        octx.clearRect(0, 0, graph.view.w, graph.view.h);
        flying = pulsing = false;
      }
      if (graph.lite && t - liteAt > LITE_RETRY_MS) (graph.lite = false), setLite(false);
      // Watch the frames of a run of motion (a gap in it, when nothing moved, isn't a missed frame).
      // A camera that moves redraws the whole scene each frame, so it counts too; a pulse alone doesn't.
      const busy = flying || camMoved;
      if (busy) {
        if (prevFrame && t - prevFrame < 200) frames.push([t, t - prevFrame]);
        prevFrame = t;
        const from = t - FLAT_WINDOW_MS;
        while (frames.length && frames[0][0] < from) frames.shift();
        if (frames.length >= 8 && frames[frames.length - 1][0] - frames[0][0] >= FLAT_WINDOW_MS * 0.8) {
          const mean = frames.reduce((a, f) => a + f[1], 0) / frames.length;
          if (!isFlat && mean > FLAT_MEAN_MS) goFlat(t);
          else if (!isFlat && !graph.lite && mean > LITE_MEAN_MS) {
            graph.lite = true;
            setLite(true);
            liteAt = t;
            frames = [];
            dirty.current = true;
          }
        }
      } else prevFrame = 0;
      if (flying || pulsing || cam.moving || placing || dirty.current || data.current) raf = requestAnimationFrame(frame);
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
    ro.observe(fr);
    // Windows of time slide: a count falls and a wait grows without any line arriving.
    const tick = setInterval(() => {
      data.current = true;
      kick();
    }, 5000);
    const follower = setInterval(() => {
      if (followNow()) {
        followDue = true;
        kick();
      }
    }, FOLLOW_MS);
    // Ctrl or ⌘ and the wheel (a pinch on a trackpad is one) zooms at the pointer; a plain wheel scrolls the page: the graph never traps it.
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      const r = el.getBoundingClientRect();
      const f = Math.exp(-e.deltaY * (e.deltaMode === 1 ? 0.05 : 0.0025));
      cam.human(zoomAt(cam.c, cam.c.k * f, e.clientX - r.left, e.clientY - r.top), bounds(graph), graph.view);
      dirty.current = true;
      kick();
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    size();
    const unwarm = warmSprites(dpr);
    kick();
    return () => {
      unwarm();
      off();
      ro.disconnect();
      clearInterval(tick);
      clearInterval(follower);
      clearTimeout(uiTimer);
      el.removeEventListener("wheel", onWheel);
      document.removeEventListener("visibilitychange", onVis);
      cancelAnimationFrame(raf);
      reduce.removeEventListener("change", setMotion);
      graph.animate = true;
      graph.lite = false;
      graph.stopMotion();
    };
  }, [graph]);

  // A node the human or the keyboard picks that the frame doesn't show is brought into view, eased.
  const reveals = (s: Selection | undefined) => {
    if (!s) return;
    const node = "node" in s ? s.node : s.vm && `agent:${s.vm}`;
    if (!node) return;
    const n = [...graph.nodes.values()].find((x) => x.id === node);
    const r: Rect | undefined = n ? agentRect(n) : node === "human" || node === "system" || node === "barre" ? hubRect(graph, node as Hub) : undefined;
    if (!r) return;
    const c = graph.camera.target;
    const v = graph.view;
    const s0 = toScreen(c, r.x, r.y);
    const whole = s0.x >= 0 && s0.y >= 0 && s0.x + r.w * c.k <= v.w && s0.y + r.h * c.k <= v.h;
    if (!whole) act.current.goTo(r, !seen(c, r, v));
  };
  useEffect(() => reveals(selected), [selected]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => reveals(focus), [focus]); // eslint-disable-line react-hooks/exhaustive-deps

  /** The pointers down on the canvas: one drags, two pinch. A click is a drag that never travelled DRAG_PX. */
  const pointers = useRef(new Map<number, { x: number; y: number }>());
  const gesture = useRef({ moved: false, sx: 0, sy: 0, dist: 0 });
  const suppress = useRef(false);

  const local = (e: { clientX: number; clientY: number }) => {
    const r = canvas.current!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const at = (e: { clientX: number; clientY: number }) => {
    const p = local(e);
    const c = graph.camera.c;
    const w = toWorld(c, p.x, p.y);
    return hit(graph, w.x, w.y, 6, c.k);
  };
  const human = (c: Cam) => {
    graph.camera.human(c, bounds(graph), graph.view);
    dirty.current = true;
    kickRef.current();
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

  const side: Record<Side, string> = {
    above: "left-2 top-2",
    below: "bottom-2 left-1/2 -translate-x-1/2",
    left: "left-2 top-1/2 -translate-y-1/2",
    right: "right-2 top-1/2 -translate-y-1/2",
  };

  return (
    <div className="relative w-full">
      <div
        ref={frameEl}
        data-steady="frame"
        data-quality={flat ? "flat" : lite ? "lite" : "full"}
        className={cn("relative w-full overflow-hidden rounded-lg border border-line bg-panel/60", attached && "rounded-b-none border-b-0")}
        style={{ height: FRAME_HEIGHT }}
      >
        <canvas
          ref={canvas}
          tabIndex={0}
          role="application"
          aria-label="The graph, drawn. Arrow keys move between its nodes and Enter opens one. Shift and the arrow keys pan, plus and minus zoom, 0 fits everything. The list says the same, in text."
          className="absolute left-0 top-0 block touch-none"
          style={{ cursor }}
          onPointerDown={(e) => {
            if (e.pointerType === "mouse" && e.button !== 0) return;
            e.currentTarget.setPointerCapture(e.pointerId);
            const p = local(e);
            pointers.current.set(e.pointerId, p);
            suppress.current = false;
            const g = gesture.current;
            if (pointers.current.size === 1) Object.assign(g, { moved: false, sx: p.x, sy: p.y });
            else {
              const [a, b] = [...pointers.current.values()];
              Object.assign(g, { moved: true, dist: Math.hypot(a.x - b.x, a.y - b.y) });
            }
          }}
          onPointerMove={(e) => {
            const prev = pointers.current.get(e.pointerId);
            if (!prev) return setCursor(at(e) ? "pointer" : "grab");
            const p = local(e);
            const g = gesture.current;
            const c = graph.camera.c;
            if (pointers.current.size === 1) {
              if (!g.moved && Math.hypot(p.x - g.sx, p.y - g.sy) < DRAG_PX) return;
              if (!g.moved) {
                g.moved = true;
                setCursor("grabbing");
                pointers.current.set(e.pointerId, p);
                return human({ ...c, x: c.x - (p.x - g.sx) / c.k, y: c.y - (p.y - g.sy) / c.k });
              }
              pointers.current.set(e.pointerId, p);
              human({ ...c, x: c.x - (p.x - prev.x) / c.k, y: c.y - (p.y - prev.y) / c.k });
            } else {
              // A pinch: zoom by how far apart the two are, around their middle, and follow the middle.
              const before = [...pointers.current.values()];
              pointers.current.set(e.pointerId, p);
              const after = [...pointers.current.values()];
              const mid = (a: { x: number; y: number }[]) => ({ x: (a[0].x + a[1].x) / 2, y: (a[0].y + a[1].y) / 2 });
              const d = Math.hypot(after[0].x - after[1].x, after[0].y - after[1].y);
              const m0 = mid(before);
              const m1 = mid(after);
              const z = zoomAt(c, c.k * (g.dist > 0 ? d / g.dist : 1), m0.x, m0.y);
              g.dist = d;
              human({ ...z, x: z.x - (m1.x - m0.x) / z.k, y: z.y - (m1.y - m0.y) / z.k });
            }
          }}
          onPointerUp={(e) => {
            pointers.current.delete(e.pointerId);
            if (gesture.current.moved) suppress.current = true;
            if (pointers.current.size === 0) setCursor(at(e) ? "pointer" : "grab");
          }}
          onPointerCancel={(e) => {
            pointers.current.delete(e.pointerId);
            if (gesture.current.moved) suppress.current = true;
          }}
          onClick={(e) => {
            if (suppress.current) {
              suppress.current = false;
              return;
            }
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
            if (e.ctrlKey || e.metaKey || e.altKey) return;
            const arrow = e.key.startsWith("Arrow");
            // Arrows move between nodes, as before; with Shift they pan.
            if (arrow && e.shiftKey) {
              e.preventDefault();
              act.current.pan(e.key === "ArrowLeft" ? -KEY_PAN : e.key === "ArrowRight" ? KEY_PAN : 0, e.key === "ArrowUp" ? -KEY_PAN : e.key === "ArrowDown" ? KEY_PAN : 0);
            } else if (e.key === "ArrowRight" || e.key === "ArrowDown") (e.preventDefault(), move(1));
            else if (e.key === "ArrowLeft" || e.key === "ArrowUp") (e.preventDefault(), move(-1));
            else if (e.key === "+" || e.key === "=") (e.preventDefault(), act.current.zoomBy(ZOOM_STEP));
            else if (e.key === "-" || e.key === "_") (e.preventDefault(), act.current.zoomBy(1 / ZOOM_STEP));
            else if (e.key === "0") (e.preventDefault(), act.current.fit());
            else if ((e.key === "Enter" || e.key === " ") && live.current.focus) (e.preventDefault(), onSelect(live.current.focus));
          }}
        />
        <canvas ref={over} aria-hidden="true" className="pointer-events-none absolute left-0 top-0" />
        <div className="absolute right-2 top-2 z-10 flex items-center gap-1 rounded-lg bg-void/70 p-1 text-xs">
          <button type="button" className="btn !px-2 !py-0.5" aria-label="Zoom out" onClick={() => act.current.zoomBy(1 / ZOOM_STEP)}>
            −
          </button>
          <span className="w-11 text-center font-mono text-muted" aria-label="Zoom">
            {zoom}%
          </span>
          <button type="button" className="btn !px-2 !py-0.5" aria-label="Zoom in" onClick={() => act.current.zoomBy(ZOOM_STEP)}>
            +
          </button>
          <button type="button" className="btn !px-2 !py-0.5" onClick={() => act.current.fit()}>
            Fit
          </button>
          <button type="button" className="btn !px-2 !py-0.5" aria-pressed={following} title="Ease the camera to where things are happening. A pan or a zoom of yours turns it off." onClick={() => act.current.follow()}>
            Follow
          </button>
        </div>
        {SIDES.map(
          (s) =>
            more[s] > 0 && (
              <button key={s} type="button" className={cn("btn absolute z-10 !px-2 !py-0.5 text-xs font-semibold", side[s])} aria-label={`${more[s]} more agent${more[s] === 1 ? "" : "s"} ${s === "above" || s === "below" ? s : `to the ${s}`}: bring them into view`} onClick={() => act.current.toward(s)}>
                <span aria-hidden>{s === "above" ? "↑" : s === "below" ? "↓" : s === "left" ? "←" : "→"} </span>+{more[s]} {s === "left" || s === "right" ? s : s}
              </button>
            ),
        )}
        {flat && (
          <p role="status" className="absolute bottom-2 left-2 z-10 max-w-[70%] rounded bg-void/80 p-1.5 text-xs text-muted">
            Drawing is flat for now: the page is missing frames, so the glow, the pulse and the travelling messages are off and the lines only count. It will come back when there is room.
          </p>
        )}
      </div>
      <p className="sr-only" aria-live="polite">
        {said}
      </p>
    </div>
  );
}
