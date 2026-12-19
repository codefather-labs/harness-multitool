import { useState } from "react";
import { ArrowUpRight, CheckCircle2, GitBranch, Search, ZoomIn, ZoomOut } from "lucide-react";
import type { GraphEdge, GraphNode, JournalItem } from "../lib/ipc";

const FLOW_NODES: GraphNode[] = [
  { id: 1, kind: "start", text: "Start CON-243", state: "done", refs: [2770], x: 40, y: 120 },
  { id: 2, kind: "process", text: "U1 · desktop-bridge", state: "done", refs: [2771], x: 210, y: 120 },
  { id: 3, kind: "process", text: "U2 · Themes & Workspace", state: "done", refs: [2772], x: 390, y: 120 },
  { id: 4, kind: "process", text: "U3 · Native Dashboard", state: "open", refs: [2773], x: 580, y: 120 },
  { id: 5, kind: "process", text: "U4 · Overlays & Settings", state: "open", refs: [2774], x: 770, y: 120 },
];

const FLOW_EDGES: GraphEdge[] = [
  { from: 1, to: 2 },
  { from: 2, to: 3 },
  { from: 3, to: 4 },
  { from: 4, to: 5 },
];

const MIND_NODES: GraphNode[] = [
  { id: 10, kind: "topic", text: "Harness Ultimatool", state: "open", refs: [2770], x: 80, y: 140 },
  { id: 11, kind: "task", text: "Dark + Light Themes", state: "done", refs: [2772], x: 320, y: 50 },
  { id: 12, kind: "task", text: "Native Project Dashboard", state: "open", refs: [2773], x: 320, y: 140 },
  { id: 13, kind: "task", text: "Message Hooks (CON-242)", state: "done", refs: [2768], x: 320, y: 230 },
  { id: 14, kind: "task", text: "Failover Mesh (CON-241)", state: "done", refs: [2757], x: 560, y: 140 },
];

const MIND_EDGES: GraphEdge[] = [
  { from: 10, to: 11, label: "theme" },
  { from: 10, to: 12, label: "built-in" },
  { from: 10, to: 13, label: "hooks" },
  { from: 12, to: 14, label: "mesh" },
];

interface Props {
  journal: JournalItem[];
  onOpenInSession: (entry: JournalItem) => void;
}

export function KnowledgeGraph({ journal, onOpenInSession }: Props) {
  const [tab, setTab] = useState<"flowchart" | "mindmap" | "journal">("flowchart");
  const [zoom, setZoom] = useState(1);
  const [query, setQuery] = useState("");
  const [selectedJournalId, setSelectedJournalId] = useState<number>(journal[0]?.id ?? 2772);

  const nodes = tab === "mindmap" ? MIND_NODES : FLOW_NODES;
  const edges = tab === "mindmap" ? MIND_EDGES : FLOW_EDGES;
  const selectedEntry = journal.find((j) => j.id === selectedJournalId) ?? journal[0];

  const matchingJournal = journal.filter(
    (j) =>
      !query.trim() ||
      j.title.toLowerCase().includes(query.toLowerCase()) ||
      j.body.toLowerCase().includes(query.toLowerCase()) ||
      j.tags.some((t) => t.toLowerCase().includes(query.toLowerCase()))
  );

  return (
    <div style={{ flex: 1, display: "flex", flexDirection: "column", minHeight: 0 }}>
      {/* Top Toolbar */}
      <div
        style={{
          padding: "10px 16px",
          borderBottom: "1px solid var(--border-subtle)",
          background: "var(--bg-surface)",
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 12,
          flexWrap: "wrap",
        }}
      >
        <div style={{ display: "flex", gap: 6 }}>
          <button className={tab === "flowchart" ? "primary" : ""} onClick={() => setTab("flowchart")}>
            Flowchart
          </button>
          <button className={tab === "mindmap" ? "primary" : ""} onClick={() => setTab("mindmap")}>
            Mind Map
          </button>
          <button className={tab === "journal" ? "primary" : ""} onClick={() => setTab("journal")}>
            Journal ({matchingJournal.length})
          </button>
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <div style={{ position: "relative" }}>
            <Search size={13} style={{ position: "absolute", left: 9, top: 9, color: "var(--text-muted)" }} />
            <input
              aria-label="Search knowledge graph"
              placeholder="Search journal + synonyms…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              style={{ paddingLeft: 28, width: 220 }}
            />
          </div>
          <span className="pill emerald">Plan Pipeline · 3/5</span>
          <button aria-label="Zoom out" onClick={() => setZoom((z) => Math.max(0.7, +(z - 0.1).toFixed(1)))}>
            <ZoomOut size={13} />
          </button>
          <button aria-label="Zoom in" onClick={() => setZoom((z) => Math.min(1.5, +(z + 0.1).toFixed(1)))}>
            <ZoomIn size={13} />
          </button>
        </div>
      </div>

      {/* Canvas + Right Detail Drawer */}
      <div style={{ flex: 1, display: "flex", minHeight: 0, overflow: "hidden" }}>
        <div className="dot-canvas" style={{ flex: 1, overflow: "auto", padding: 20 }}>
          {tab === "journal" ? (
            <div style={{ display: "flex", flexDirection: "column", gap: 10, maxWidth: 780 }}>
              {matchingJournal.map((j) => (
                <article
                  key={j.id}
                  className="card"
                  onClick={() => setSelectedJournalId(j.id)}
                  style={{
                    cursor: "pointer",
                    borderColor: j.id === selectedEntry?.id ? "var(--accent-amber)" : "var(--border-subtle)",
                  }}
                >
                  <div style={{ display: "flex", justifyContent: "space-between", marginBottom: 4 }}>
                    <strong className="mono">#{j.id} · {j.title}</strong>
                    <span className={`pill ${j.status === "verified" ? "emerald" : "amber"}`}>{j.status}</span>
                  </div>
                  <div style={{ color: "var(--text-secondary)", fontSize: 12.5 }}>{j.body}</div>
                </article>
              ))}
            </div>
          ) : (
            <svg
              aria-label={tab === "mindmap" ? "Mind Map canvas" : "Flowchart canvas"}
              viewBox="0 0 960 320"
              style={{ width: `${Math.round(100 * zoom)}%`, minWidth: 720, height: 320 }}
            >
              {edges.map((edge, idx) => {
                const a = nodes.find((n) => n.id === edge.from);
                const b = nodes.find((n) => n.id === edge.to);
                if (!a || !b) return null;
                const x1 = a.x + 145;
                const y1 = a.y + 22;
                const x2 = b.x;
                const y2 = b.y + 22;
                const cx = (x1 + x2) / 2;
                return (
                  <g key={idx}>
                    <path
                      d={`M ${x1} ${y1} C ${cx} ${y1}, ${cx} ${y2}, ${x2} ${y2}`}
                      stroke={b.state === "done" ? "var(--accent-emerald)" : "var(--accent-amber)"}
                      strokeWidth="2.2"
                      fill="none"
                    />
                    {edge.label && (
                      <text x={cx} y={(y1 + y2) / 2 - 6} textAnchor="middle" fill="var(--text-muted)" fontSize="10">
                        {edge.label}
                      </text>
                    )}
                  </g>
                );
              })}

              {nodes.map((node) => {
                const stroke =
                  node.state === "done"
                    ? "var(--accent-emerald)"
                    : node.state === "dropped"
                      ? "var(--accent-crimson)"
                      : "var(--accent-amber)";
                return (
                  <g
                    key={node.id}
                    role="button"
                    tabIndex={0}
                    onClick={() => node.refs[0] && setSelectedJournalId(node.refs[0])}
                    style={{ cursor: "pointer" }}
                  >
                    <rect
                      x={node.x}
                      y={node.y}
                      width="145"
                      height="44"
                      rx="10"
                      fill="var(--bg-card)"
                      stroke={stroke}
                      strokeWidth="1.8"
                    />
                    <text
                      x={node.x + 72}
                      y={node.y + 26}
                      textAnchor="middle"
                      fill="var(--text-primary)"
                      fontSize="11"
                      fontWeight="600"
                    >
                      {node.text}
                    </text>
                  </g>
                );
              })}
            </svg>
          )}
        </div>

        {/* Right Detail Drawer */}
        {selectedEntry && (
          <aside className="inspector" data-testid="graph-detail-drawer">
            <div className="section-label">
              <span>
                <GitBranch size={12} style={{ verticalAlign: "-2px", marginRight: 4 }} />
                Journal #{selectedEntry.id}
              </span>
              <span className={`pill ${selectedEntry.status === "verified" ? "emerald" : "amber"}`}>
                {selectedEntry.status}
              </span>
            </div>
            <h3 style={{ margin: 0, fontSize: 15 }}>{selectedEntry.title}</h3>
            <p style={{ margin: 0, color: "var(--text-secondary)", fontSize: 12.5 }}>{selectedEntry.body}</p>
            <div style={{ display: "flex", gap: 5, flexWrap: "wrap" }}>
              {selectedEntry.tags.map((t) => (
                <span key={t} className="pill">{t}</span>
              ))}
            </div>
            {selectedEntry.proofs && selectedEntry.proofs.length > 0 && (
              <div className="card" style={{ padding: 10, background: "var(--bg-elevated)" }}>
                <div className="section-label" style={{ marginBottom: 6 }}>
                  <span>Verified Proofs</span>
                  <CheckCircle2 size={12} color="var(--accent-emerald)" />
                </div>
                <ul style={{ margin: 0, paddingLeft: 16, fontSize: 12, color: "var(--text-secondary)" }}>
                  {selectedEntry.proofs.map((p) => (
                    <li key={p}>{p}</li>
                  ))}
                </ul>
              </div>
            )}
            <button className="primary" onClick={() => onOpenInSession(selectedEntry)}>
              <ArrowUpRight size={13} /> Open in Session
            </button>
          </aside>
        )}
      </div>
    </div>
  );
}
