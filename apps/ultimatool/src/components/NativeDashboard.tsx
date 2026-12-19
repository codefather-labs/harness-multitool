import { useState } from "react";
import { FolderOpen, RefreshCw, Search, Shield } from "lucide-react";
import type { JournalItem, OpenedProject, VerifierGateStatus } from "../lib/ipc";

interface Props {
  project: OpenedProject | null;
  dashboardUrl: string | null;
  journal: JournalItem[];
  mapsCount: number;
  monitorsCount: number;
  daemonConnected: boolean;
  verifierGate?: VerifierGateStatus;
  onOpenProject: () => void;
  onRefresh: () => void;
  onOpenInChat: (entry: JournalItem) => void;
  onOpenGraph: () => void;
}

export function NativeDashboard({
  project,
  dashboardUrl,
  journal,
  mapsCount,
  monitorsCount,
  daemonConnected,
  verifierGate,
  onOpenProject,
  onRefresh,
  onOpenInChat,
  onOpenGraph,
}: Props) {
  const [filter, setFilter] = useState("");

  if (!project) {
    return (
      <main className="empty-state">
        <FolderOpen size={36} color="var(--text-muted)" />
        <h2 style={{ margin: "6px 0 0", fontSize: 20 }}>No Project Open</h2>
        <p style={{ margin: 0, maxWidth: 460, color: "var(--text-secondary)" }}>
          Open any local folder with a <code>.harness</code> directory to view its live Project Dashboard, dynamic Knowledge Graph, Mind Maps, Flowcharts, and Journal.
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
          title={`${project.name} · Live Project Dashboard`}
          src={`${dashboardUrl}${sep}tab=updates`}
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

  const filtered = journal.filter(
    (j) =>
      !filter.trim() ||
      j.title.toLowerCase().includes(filter.toLowerCase()) ||
      j.tags.some((t) => t.toLowerCase().includes(filter.toLowerCase())) ||
      String(j.id).includes(filter)
  );

  const pending = filtered.filter((j) => j.status === "pending");
  const inProgress = filtered.filter((j) => j.status === "in_progress");
  const verified = filtered.filter((j) => j.status === "verified");

  const columns = [
    { key: "pending", title: "Pending", items: pending },
    { key: "in_progress", title: "In Progress", items: inProgress },
    { key: "verified", title: "Verified", items: verified },
  ];

  return (
    <main style={{ flex: 1, display: "flex", flexDirection: "column", gap: 16, padding: 20, overflowY: "auto" }}>
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 10 }}>
        <div>
          <h2 style={{ margin: 0, fontSize: 19, display: "flex", alignItems: "center", gap: 8 }}>
            <span>{project.name} · Project Dashboard</span>
            {project.has_harness && <span className="pill emerald">.harness</span>}
          </h2>
          <div className="mono" style={{ fontSize: 11.5, color: "var(--text-muted)" }}>
            {project.root}
          </div>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <div style={{ position: "relative" }}>
            <Search size={13} style={{ position: "absolute", left: 9, top: 9, color: "var(--text-muted)" }} />
            <input
              aria-label="Filter dashboard tickets"
              placeholder="Filter entries…"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              style={{ paddingLeft: 28, width: 190 }}
            />
          </div>
          <button onClick={onRefresh}>
            <RefreshCw size={13} /> Refresh
          </button>
          <button onClick={onOpenGraph}>Knowledge Graph</button>
        </div>
      </div>

      {verifierGate && verifierGate.active && (
        <div
          className="card"
          data-testid="dashboard-verifier-strip"
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            padding: "10px 14px",
            borderColor: "var(--accent-amber-border)",
            background: "var(--accent-amber-soft)",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5 }}>
            <Shield size={15} color="var(--accent-amber)" />
            <strong>Verifier Gate · Round {Math.max(1, verifierGate.round)}</strong>
            <span className="pill amber">{verifierGate.phase}</span>
          </div>
        </div>
      )}

      <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(170px, 1fr))", gap: 12 }}>
        <div className="card" style={{ padding: 14 }}>
          <div style={{ fontSize: 11, color: "var(--text-muted)", textTransform: "uppercase" }}>Open Work</div>
          <div style={{ fontSize: 22, fontWeight: 700, marginTop: 4 }}>{pending.length + inProgress.length}</div>
        </div>
        <div className="card" style={{ padding: 14 }}>
          <div style={{ fontSize: 11, color: "var(--text-muted)", textTransform: "uppercase" }}>Verified</div>
          <div style={{ fontSize: 22, fontWeight: 700, marginTop: 4 }}>{verified.length}</div>
        </div>
        <div className="card" style={{ padding: 14 }}>
          <div style={{ fontSize: 11, color: "var(--text-muted)", textTransform: "uppercase" }}>Knowledge Maps</div>
          <div style={{ fontSize: 22, fontWeight: 700, marginTop: 4 }}>{mapsCount}</div>
        </div>
        <div className="card" style={{ padding: 14 }}>
          <div style={{ fontSize: 11, color: "var(--text-muted)", textTransform: "uppercase" }}>Daemon</div>
          <div style={{ fontSize: 14, fontWeight: 600, marginTop: 8 }}>
            {daemonConnected ? `Connected · ${monitorsCount} monitors` : "Offline"}
          </div>
        </div>
      </div>

      {journal.length === 0 ? (
        <div className="card" style={{ padding: 28, textAlign: "center", color: "var(--text-secondary)" }}>
          {daemonConnected
            ? "No journal entries in this project yet."
            : "Start the local harness daemon to load live .harness journal entries for this project."}
        </div>
      ) : (
        <div style={{ display: "grid", gridTemplateColumns: "repeat(3, 1fr)", gap: 12 }}>
          {columns.map((col) => (
            <div key={col.key} className="card" style={{ padding: 12, display: "flex", flexDirection: "column", gap: 8 }}>
              <div style={{ display: "flex", justifyContent: "space-between", fontWeight: 700, fontSize: 12.5 }}>
                <span>{col.title}</span>
                <span className="pill">{col.items.length}</span>
              </div>
              {col.items.map((item) => (
                <button
                  key={item.id}
                  onClick={() => onOpenInChat(item)}
                  style={{
                    flexDirection: "column",
                    alignItems: "flex-start",
                    textAlign: "left",
                    padding: 10,
                    background: "var(--bg-elevated)",
                  }}
                >
                  <span className="mono" style={{ fontSize: 11, color: "var(--text-muted)" }}>#{item.id}</span>
                  <span style={{ fontWeight: 600, fontSize: 12.5 }}>{item.title}</span>
                </button>
              ))}
            </div>
          ))}
        </div>
      )}
    </main>
  );
}
