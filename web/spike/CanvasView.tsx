// The same graph on one canvas: the whole scene drawn every frame from the store, nodes as
// rounded rectangles, edges as lines, particles at the point their time says.

import { useEffect, useRef } from "react";
import { COLORS, HEIGHT, HUBS, WIDTH, type Hub, type Store } from "./model.ts";

export function CanvasView({ store }: { store: Store }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current!;
    const ctx = canvas.getContext("2d")!;
    let raf = 0;
    const draw = (now: number) => {
      store.prune(now);
      ctx.clearRect(0, 0, WIDTH, HEIGHT);
      const hubs = Object.keys(HUBS) as Hub[];
      ctx.strokeStyle = "#c7ccd4";
      ctx.lineWidth = 1;
      ctx.beginPath();
      for (const a of store.agents.values()) {
        for (const h of hubs) {
          ctx.moveTo(a.x + 40, a.y + 20);
          ctx.lineTo(HUBS[h].x + 35, HUBS[h].y + 20);
        }
      }
      ctx.stroke();
      ctx.font = "10px sans-serif";
      ctx.textBaseline = "top";
      for (const a of store.agents.values()) {
        ctx.fillStyle = COLORS[a.state];
        ctx.beginPath();
        ctx.roundRect(a.x, a.y, 80, 40, 6);
        ctx.fill();
        ctx.fillStyle = "#fff";
        ctx.fillText(a.ticket, a.x + 3, a.y + 4);
        ctx.fillText(a.vm.slice(0, 12), a.x + 3, a.y + 18);
      }
      ctx.strokeStyle = "#111";
      ctx.lineWidth = 2;
      ctx.font = "12px sans-serif";
      for (const h of hubs) {
        ctx.fillStyle = "#fff";
        ctx.beginPath();
        ctx.roundRect(HUBS[h].x, HUBS[h].y, 70, 40, 6);
        ctx.fill();
        ctx.stroke();
        ctx.fillStyle = "#111";
        ctx.fillText(HUBS[h].label, HUBS[h].x + 12, HUBS[h].y + 14);
      }
      for (const p of store.particles) {
        const a = store.agents.get(p.agent);
        if (!a) continue;
        const f = Math.min(1, (now - p.t0) / p.dur) * (p.refused ? 0.5 : 1);
        const ax = a.x + 40;
        const ay = a.y + 20;
        const hx = HUBS[p.hub].x + 35;
        const hy = HUBS[p.hub].y + 20;
        const g = p.inbound ? 1 - f : f;
        ctx.fillStyle = p.refused ? "#dc2626" : "#111";
        ctx.beginPath();
        ctx.arc(ax + (hx - ax) * g, ay + (hy - ay) * g, 4, 0, Math.PI * 2);
        ctx.fill();
      }
      raf = requestAnimationFrame(draw);
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [store]);
  return <canvas ref={ref} width={WIDTH} height={HEIGHT} style={{ width: WIDTH, height: HEIGHT }} />;
}
