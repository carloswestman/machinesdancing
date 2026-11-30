// The graph with React Flow: a custom node per agent, a custom edge per agent and hub that draws
// its particles (an SVG circle following the edge's path), and the store's changes handed to
// React at most once per frame.

import { memo, useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { Background, Handle, Position, ReactFlow, getStraightPath, type EdgeProps, type Node, type Edge, type NodeProps } from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { COLORS, HUBS, edgeId, type Hub, type Store } from "./model.ts";

let store: Store;

const AgentNode = memo(function AgentNode({ id, data }: NodeProps) {
  const state = useSyncExternalStore(
    (f) => store.onNode(id, f),
    () => store.agents.get(id)?.state ?? "idle",
  );
  return (
    <div style={{ width: 80, height: 40, background: COLORS[state], color: "#fff", borderRadius: 6, fontSize: 10, padding: 3, lineHeight: 1.2 }}>
      <Handle type="target" position={Position.Left} style={{ opacity: 0 }} />
      <div>{String(data.ticket)}</div>
      <div>{id.slice(0, 12)}</div>
      <Handle type="source" position={Position.Right} style={{ opacity: 0 }} />
    </div>
  );
});

const HubNode = memo(function HubNode({ data }: NodeProps) {
  return (
    <div style={{ width: 70, height: 40, border: "2px solid #111", borderRadius: 6, background: "#fff", fontSize: 12, textAlign: "center", lineHeight: "36px" }}>
      <Handle type="target" position={Position.Left} style={{ opacity: 0 }} />
      {String(data.label)}
      <Handle type="source" position={Position.Right} style={{ opacity: 0 }} />
    </div>
  );
});

const ParticleEdge = memo(function ParticleEdge({ id, sourceX, sourceY, targetX, targetY, data }: EdgeProps) {
  const ps = useSyncExternalStore(
    (f) => store.onEdge(id, f),
    () => store.edge(id),
  );
  const [path] = getStraightPath({ sourceX, sourceY, targetX, targetY });
  const [back] = getStraightPath({ sourceX: targetX, sourceY: targetY, targetX: sourceX, targetY: sourceY });
  void data;
  return (
    <g>
      <path d={path} stroke="#c7ccd4" strokeWidth={1} fill="none" />
      {ps.map((p) => (
        <circle key={p.id} r={4} fill={p.refused ? "#dc2626" : "#111"}>
          <animateMotion dur={`${p.dur}ms`} repeatCount="1" fill="freeze" path={p.inbound ? back : path} {...(p.refused ? { keyPoints: "0;0.5", keyTimes: "0;1", calcMode: "linear" } : {})} />
        </circle>
      ))}
    </g>
  );
});

const nodeTypes = { agent: AgentNode, hub: HubNode };
const edgeTypes = { particle: ParticleEdge };

export function ReactFlowView({ store: s }: { store: Store }) {
  store = s;
  const structure = useSyncExternalStore(s.onStructure, () => s.structure);
  const hubs: Node[] = useMemo(() => (Object.keys(HUBS) as Hub[]).map((h) => ({ id: h, type: "hub", position: { x: HUBS[h].x, y: HUBS[h].y }, data: { label: HUBS[h].label }, draggable: false })), []);
  const [graph, setGraph] = useState<{ nodes: Node[]; edges: Edge[] }>({ nodes: hubs, edges: [] });
  useEffect(() => {
    const nodes: Node[] = [...hubs];
    const edges: Edge[] = [];
    for (const a of s.agents.values()) {
      nodes.push({ id: a.vm, type: "agent", position: { x: a.x, y: a.y }, data: { ticket: a.ticket }, draggable: false });
      for (const h of Object.keys(HUBS) as Hub[]) edges.push({ id: edgeId(a.vm, h), source: a.vm, target: h, type: "particle" });
    }
    setGraph({ nodes, edges });
  }, [structure, hubs, s]);
  // Particles that are over leave their edge.
  useEffect(() => {
    const t = setInterval(() => s.prune(performance.now()), 250);
    return () => clearInterval(t);
  }, [s]);
  return (
    <ReactFlow
      nodes={graph.nodes}
      edges={graph.edges}
      nodeTypes={nodeTypes}
      edgeTypes={edgeTypes}
      defaultViewport={{ x: 0, y: 0, zoom: 1 }}
      nodesDraggable={false}
      nodesConnectable={false}
      elementsSelectable={false}
      panOnDrag={false}
      zoomOnScroll={false}
      proOptions={{ hideAttribution: true }}
    >
      <Background />
    </ReactFlow>
  );
}
