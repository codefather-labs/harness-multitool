import { useEffect, useState } from "react";
import { ArrowUpRight, GitBranch, Network } from "lucide-react";
import { fetchProjectMapPreview, type BridgeContext, type MapPreviewData } from "../lib/ipc";

interface Props {
  ctx: BridgeContext | null;
  mapId: number;
  mapTab: "flowcharts" | "mindmaps";
  revision?: number;
  fallbackTitle?: string;
  onOpenDashboardTab?: (tab: "mindmaps" | "flowcharts") => void;
}

function truncate(text: string, max: number): string {
  const s = text.trim();
  return s.length > max ? `${s.slice(0, max - 1)}…` : s;
}

function FlowchartMiniSvg({ data }: { data: MapPreviewData }) {
  // Filter out the synthetic topic root node for flowchart display
  const nodes = data.nodes.filter((n) => n.kind !== "topic").slice(0, 6);
  if (nodes.length === 0) {
    return (
      <div style={{ fontSize: 12, color: "var(--text-muted)" }}>
        Flowchart #{data.id} has no steps yet.
      </div>
    );
  }
  const nodeW = 128;
  const nodeH = 38;
  const gap = 30;
  const padX = 18;
  const totalW = Math.max(420, padX * 2 + nodes.length * nodeW + (nodes.length - 1) * gap);
  const totalH = 104;
  const cy = totalH / 2;

  return (
    <svg
      viewBox={`0 0 ${totalW} ${totalH}`}
      width="100%"
      height={totalH}
      role="img"
      aria-label={`Inline flowchart preview ${data.title}`}
      style={{ maxWidth: totalW, display: "block" }}
    >
      <defs>
        <marker
          id={`arrow-${data.id}`}
          viewBox="0 0 10 10"
          refX="8"
          refY="5"
          markerWidth="6"
          markerHeight="6"
          orient="auto-start-reverse"
        >
          <path d="M 0 1 L 8 5 L 0 9 z" fill="var(--border-strong)" />
        </marker>
      </defs>

      {nodes.map((n, idx) => {
        const x = padX + idx * (nodeW + gap);
        const y = cy - nodeH / 2;
        const isStartOrEnd = n.kind === "start" || n.kind === "end";
        const isDone = n.state === "done";
        const isActive = !isDone && !isStartOrEnd && n.state === "open" && idx === nodes.findIndex((k) => k.state !== "done" && k.kind !== "start");
        const stroke = isDone
          ? "var(--accent-emerald)"
          : isActive
            ? "var(--accent-indigo)"
            : "var(--border-strong)";
        const fill = isDone
          ? "var(--accent-emerald-soft)"
          : isActive
            ? "var(--accent-indigo-soft)"
            : "var(--bg-surface)";
        const dotColor = isDone
          ? "var(--accent-emerald)"
          : isActive
            ? "var(--accent-indigo-bright)"
            : "var(--text-muted)";

        return (
          <g key={n.id}>
            {idx < nodes.length - 1 && (
              <line
                x1={x + nodeW + 2}
                y1={cy}
                x2={x + nodeW + gap - 4}
                y2={cy}
                stroke="var(--border-strong)"
                strokeWidth="1.5"
                markerEnd={`url(#arrow-${data.id})`}
              />
            )}
            <rect
              x={x}
              y={y}
              width={nodeW}
              height={nodeH}
              rx={isStartOrEnd ? 19 : 9}
              fill={fill}
              stroke={stroke}
              strokeWidth="1.25"
            />
            {!isStartOrEnd && <circle cx={x + 14} cy={cy} r={3.5} fill={dotColor} />}
            <text
              x={isStartOrEnd ? x + nodeW / 2 : x + 24}
              y={cy + 4}
              textAnchor={isStartOrEnd ? "middle" : "start"}
              fill="var(--text-primary)"
              fontSize="11.5"
              fontWeight="500"
              fontFamily="Inter, system-ui, sans-serif"
            >
              {truncate(n.text, isStartOrEnd ? 14 : 13)}
            </text>
            {isDone && (
              <text
                x={x + nodeW - 12}
                y={cy + 4}
                textAnchor="middle"
                fill="var(--accent-emerald)"
                fontSize="11"
                fontWeight="700"
              >
                ✓
              </text>
            )}
          </g>
        );
      })}
    </svg>
  );
}

function MindMapMiniSvg({ data }: { data: MapPreviewData }) {
  const rootNode = data.nodes.find((n) => n.id === data.root) ?? data.nodes[0];
  const children = data.nodes.filter((n) => rootNode && n.id !== rootNode.id).slice(0, 6);
  const leftNodes = children.filter((_, i) => i % 2 === 0);
  const rightNodes = children.filter((_, i) => i % 2 === 1);

  const w = 560;
  const rows = Math.max(2, leftNodes.length, rightNodes.length);
  const h = Math.max(132, rows * 44 + 24);
  const cx = w / 2;
  const cy = h / 2;
  const rootW = 152;
  const rootH = 38;
  const childW = 156;
  const childH = 32;

  const renderBranch = (node: MapPreviewData["nodes"][number], side: "left" | "right", idx: number, count: number) => {
    const span = Math.max(1, count - 1);
    const topY = 26;
    const bottomY = h - 26;
    const ny = count === 1 ? cy : topY + (idx / span) * (bottomY - topY);
    const nx = side === "left" ? 18 : w - 18 - childW;
    const startX = side === "left" ? cx - rootW / 2 : cx + rootW / 2;
    const endX = side === "left" ? nx + childW : nx;
    const midX = (startX + endX) / 2;
    const kindColor =
      node.kind === "decision"
        ? "var(--accent-emerald)"
        : node.kind === "task" || node.kind === "goal"
          ? "var(--accent-indigo-bright)"
          : node.kind === "dead-end"
            ? "var(--accent-crimson)"
            : "var(--accent-cyan)";

    return (
      <g key={node.id}>
        <path
          d={`M ${startX} ${cy} C ${midX} ${cy}, ${midX} ${ny}, ${endX} ${ny}`}
          fill="none"
          stroke="var(--border-strong)"
          strokeWidth="1.25"
        />
        <rect
          x={nx}
          y={ny - childH / 2}
          width={childW}
          height={childH}
          rx={8}
          fill="var(--bg-surface)"
          stroke="var(--border-subtle)"
          strokeWidth="1.15"
        />
        <text
          x={nx + 10}
          y={ny + 3.5}
          fill="var(--text-primary)"
          fontSize="11"
          fontWeight="500"
          fontFamily="Inter, system-ui, sans-serif"
        >
          {truncate(node.text, 15)}
        </text>
        <text
          x={nx + childW - 8}
          y={ny + 3.5}
          textAnchor="end"
          fill={kindColor}
          fontSize="9.5"
          fontWeight="600"
          fontFamily="JetBrains Mono, monospace"
        >
          {truncate(node.kind || "note", 8)}
        </text>
      </g>
    );
  };

  return (
    <svg
      viewBox={`0 0 ${w} ${h}`}
      width="100%"
      height={h}
      role="img"
      aria-label={`Inline mind map preview ${data.title}`}
      style={{ maxWidth: w, display: "block" }}
    >
      {leftNodes.map((n, i) => renderBranch(n, "left", i, leftNodes.length))}
      {rightNodes.map((n, i) => renderBranch(n, "right", i, rightNodes.length))}
      <rect
        x={cx - rootW / 2}
        y={cy - rootH / 2}
        width={rootW}
        height={rootH}
        rx={9}
        fill="var(--accent-indigo-soft)"
        stroke="var(--accent-indigo)"
        strokeWidth="1.4"
      />
      <circle cx={cx - rootW / 2 + 14} cy={cy} r={3.5} fill="var(--accent-indigo-bright)" />
      <text
        x={cx - rootW / 2 + 24}
        y={cy + 4}
        fill="var(--text-primary)"
        fontSize="11.5"
        fontWeight="600"
        fontFamily="Inter, system-ui, sans-serif"
      >
        {truncate(rootNode?.text || data.title, 18)}
      </text>
    </svg>
  );
}

export function InlineMapCard({ ctx, mapId, mapTab, revision = 1, fallbackTitle, onOpenDashboardTab }: Props) {
  const [preview, setPreview] = useState<MapPreviewData | null>(null);

  useEffect(() => {
    if (!ctx || !mapId) return;
    let alive = true;
    void fetchProjectMapPreview(ctx, mapId).then((res) => {
      if (alive && res) setPreview(res);
    });
    return () => {
      alive = false;
    };
  }, [ctx?.data_dir, ctx?.root, mapId, revision]);

  if (!preview) return null;

  const isFlowchart = preview.kind === "flowchart" || mapTab === "flowcharts";

  return (
    <div className="inline-map-card" data-testid={`inline-map-card-${preview.kind}`}>
      <div className="inline-map-head">
        <div style={{ display: "inline-flex", alignItems: "center", gap: 7, minWidth: 0 }}>
          {isFlowchart ? (
            <GitBranch size={13.5} color="var(--accent-emerald)" style={{ flexShrink: 0 }} />
          ) : (
            <Network size={13.5} color="var(--accent-indigo-bright)" style={{ flexShrink: 0 }} />
          )}
          <strong style={{ fontSize: 12.25, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
            {isFlowchart ? "Flowchart" : "Mind Map"} #{preview.id} · {preview.title || fallbackTitle}
          </strong>
        </div>
        {onOpenDashboardTab && (
          <button
            type="button"
            onClick={() => onOpenDashboardTab(isFlowchart ? "flowcharts" : "mindmaps")}
            style={{ padding: "3px 8px", fontSize: 11.5, borderRadius: 6 }}
          >
            <span>{isFlowchart ? "Open Full Canvas" : "Open 3D Galaxy"}</span>
            <ArrowUpRight size={12} />
          </button>
        )}
      </div>
      <div className="inline-map-canvas dot-canvas">
        {isFlowchart ? <FlowchartMiniSvg data={preview} /> : <MindMapMiniSvg data={preview} />}
      </div>
    </div>
  );
}
