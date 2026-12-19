import { useState } from "react";
import { FolderOpen, GitBranch } from "lucide-react";
import type { GraphMapSummary, JournalItem, OpenedProject } from "../lib/ipc";
import { SelectMenu } from "./SelectMenu";

interface Props {
  project: OpenedProject | null;
  dashboardUrl: string | null;
  maps: GraphMapSummary[];
  journal: JournalItem[];
  onOpenProject: () => void;
  onOpenInChat: (entry: JournalItem) => void;
}

export function KnowledgeGraph({ project, dashboardUrl, maps, journal, onOpenProject, onOpenInChat }: Props) {
  const [selectedMapId, setSelectedMapId] = useState<number | null>(null);

  if (!project) {
    return (
      <main className="empty-state">
        <GitBranch size={36} color="var(--text-muted)" />
        <h2 style={{ margin: "6px 0 0", fontSize: 20 }}>Knowledge Graph</h2>
        <p style={{ margin: 0, maxWidth: 460, color: "var(--text-secondary)" }}>
          Open a project with a <code>.harness</code> folder to browse its live dynamic graph, mind maps, flowcharts, and journal entries.
        </p>
        <button className="primary" onClick={onOpenProject} style={{ marginTop: 8 }}>
          <FolderOpen size={14} /> Open Project…
        </button>
      </main>
    );
  }

  if (dashboardUrl) {
    const sep = dashboardUrl.includes("?") ? "&" : "?";
    return (
      <main style={{ flex: 1, display: "flex", flexDirection: "column", minHeight: 0, overflow: "hidden" }}>
        <iframe
          title={`${project.name} · Mind Maps & Flowcharts`}
          src={`${dashboardUrl}${sep}tab=mindmaps`}
          style={{
            flex: 1,
            width: "100%",
            height: "100%",
            border: "none",
            background: "var(--bg-app)",
          }}
        />
      </main>
    );
  }

  const activeMap = maps.find((m) => m.id === selectedMapId) ?? maps[0] ?? null;

  return (
    <main style={{ flex: 1, display: "flex", flexDirection: "column", padding: 20, gap: 16, overflowY: "auto" }}>
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 10 }}>
        <div>
          <h2 style={{ margin: 0, fontSize: 19 }}>{project.name} · Knowledge Graph</h2>
          <div style={{ fontSize: 12, color: "var(--text-muted)" }}>
            {maps.length} maps · {journal.length} journal entries
          </div>
        </div>
        {maps.length > 0 && (
          <SelectMenu
            ariaLabel="Select map"
            value={String(activeMap?.id ?? "")}
            options={maps.map((m) => ({
              value: String(m.id),
              label: `#${m.id} · ${m.title} (${m.kind})`,
            }))}
            onChange={(val) => setSelectedMapId(Number(val))}
            minWidth={240}
          />
        )}
      </div>

      {!activeMap ? (
        <div className="card" style={{ padding: 28, textAlign: "center", color: "var(--text-secondary)" }}>
          No mind maps or flowcharts found in <code>{project.name}</code> yet.
        </div>
      ) : (
        <div className="card dot-canvas" style={{ flex: 1, minHeight: 340, padding: 16, overflow: "auto" }}>
          <div style={{ fontWeight: 700, marginBottom: 12 }}>
            #{activeMap.id} · {activeMap.title}
          </div>
          <div style={{ display: "flex", flexWrap: "wrap", gap: 10 }}>
            {activeMap.nodes.map((n) => (
              <div
                key={n.id}
                className="card"
                style={{
                  padding: "10px 14px",
                  minWidth: 180,
                  borderColor: n.state === "done" ? "var(--accent-emerald)" : "var(--border-strong)",
                }}
              >
                <div style={{ fontSize: 10.5, color: "var(--text-muted)", textTransform: "uppercase" }}>
                  {n.kind} · {n.state}
                </div>
                <div style={{ fontWeight: 600, marginTop: 4 }}>{n.text}</div>
              </div>
            ))}
          </div>
        </div>
      )}

      {journal.length > 0 && (
        <div className="card" style={{ padding: 14 }}>
          <div style={{ fontWeight: 700, marginBottom: 8 }}>Recent Journal Entries</div>
          <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
            {journal.slice(0, 8).map((entry) => (
              <button
                key={entry.id}
                onClick={() => onOpenInChat(entry)}
                style={{ justifyContent: "space-between", background: "var(--bg-elevated)" }}
              >
                <span>
                  <span className="mono" style={{ color: "var(--text-muted)", marginRight: 8 }}>#{entry.id}</span>
                  {entry.title}
                </span>
                <span className="pill">{entry.status}</span>
              </button>
            ))}
          </div>
        </div>
      )}
    </main>
  );
}
