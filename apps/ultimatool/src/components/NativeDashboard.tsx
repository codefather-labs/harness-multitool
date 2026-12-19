import { useState } from "react";
import {
  Activity,
  ArrowUpRight,
  CheckCircle2,
  Clock,
  GitBranch,
  Globe,
  Radio,
  Rocket,
  Search,
  Shield,
} from "lucide-react";
import type { JournalItem, MeshNode, VerifierGateStatus } from "../lib/ipc";

interface Props {
  project: string;
  journal: JournalItem[];
  mesh: MeshNode[];
  verifierGate?: VerifierGateStatus;
  onOpenInSession: (entry: JournalItem) => void;
  onOpenGraph: () => void;
}

export function NativeDashboard({ project, journal, mesh, verifierGate, onOpenInSession, onOpenGraph }: Props) {
  const [tunnelOpen, setTunnelOpen] = useState(false);
  const [filter, setFilter] = useState("");

  const filtered = journal.filter(
    (j) =>
      j.title.toLowerCase().includes(filter.toLowerCase()) ||
      j.tags.some((t) => t.toLowerCase().includes(filter.toLowerCase())) ||
      String(j.id).includes(filter)
  );

  const pending = filtered.filter((j) => j.status === "pending");
  const inProgress = filtered.filter((j) => j.status === "in_progress");
  const verified = filtered.filter((j) => j.status === "verified");

  const columns: { key: string; title: string; badge: string; items: JournalItem[] }[] = [
    { key: "pending", title: "Pending", badge: "", items: pending },
    { key: "in_progress", title: "In Progress", badge: "amber", items: inProgress },
    { key: "verified", title: "Verified", badge: "emerald", items: verified },
  ];

  return (
    <main style={{ flex: 1, display: "flex", flexDirection: "column", gap: 16, padding: 18, overflowY: "auto" }}>
      {/* Native Dashboard Header */}
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 10 }}>
        <div>
          <h2 style={{ margin: 0, fontSize: 19, display: "flex", alignItems: "center", gap: 8 }}>
            <span>{project} · Native Project Dashboard</span>
            <span className="pill amber">Built-In</span>
          </h2>
          <div style={{ fontSize: 12, color: "var(--text-muted)" }}>
            Embedded directly inside Harness Ultimatool — live daemon sync, no external Chrome tab needed
          </div>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <div style={{ position: "relative" }}>
            <Search size={13} style={{ position: "absolute", left: 9, top: 9, color: "var(--text-muted)" }} />
            <input
              aria-label="Filter dashboard tickets"
              placeholder="Filter tickets or #id…"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              style={{ paddingLeft: 28, width: 200 }}
            />
          </div>
          <button
            className={tunnelOpen ? "emerald" : ""}
            onClick={() => setTunnelOpen((v) => !v)}
          >
            <Globe size={13} /> {tunnelOpen ? "Public Tunnel: Live" : "Public Tunnel: Off"}
          </button>
        </div>
      </div>

      {/* Active Verifier Gate Strip (CON-244) */}
      {verifierGate && verifierGate.active && (
        <div
          className="card"
          data-testid="dashboard-verifier-strip"
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 12,
            padding: "10px 14px",
            borderColor: "var(--accent-amber-border)",
            background: "var(--accent-amber-soft)",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5 }}>
            <Shield size={15} color="var(--accent-amber)" />
            <strong>Verifier Gate · Flowchart #{verifierGate.flowchart}</strong>
            <span className="pill amber">Round {Math.max(1, verifierGate.round)} · {verifierGate.phase.replace("_", " ")}</span>
            <span className="mono" style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
              {verifierGate.verifier_nick}
            </span>
          </div>
          <span style={{ fontSize: 11.5, color: "var(--text-muted)" }}>
            A2A Review/Rework Gate · Self-close blocked (HTTP 403)
          </span>
        </div>
      )}

      {/* 4 KPI Stat Cards */}
      <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(180px, 1fr))", gap: 12 }}>
        <div className="card">
          <div className="section-label">
            <span>Tasks Verified</span>
            <CheckCircle2 size={14} color="var(--accent-emerald)" />
          </div>
          <div style={{ fontSize: 24, fontWeight: 700, marginTop: 6 }}>{verified.length}</div>
          <div style={{ fontSize: 11.5, color: "var(--text-muted)" }}>Proof-backed in project journal</div>
        </div>
        <div className="card">
          <div className="section-label">
            <span>Open Work</span>
            <Clock size={14} color="var(--accent-amber)" />
          </div>
          <div style={{ fontSize: 24, fontWeight: 700, marginTop: 6 }}>{pending.length + inProgress.length}</div>
          <div style={{ fontSize: 11.5, color: "var(--text-muted)" }}>{inProgress.length} in progress · {pending.length} pending</div>
        </div>
        <div className="card">
          <div className="section-label">
            <span>Mesh Nodes Online</span>
            <Radio size={14} color="var(--accent-cyan)" />
          </div>
          <div style={{ fontSize: 24, fontWeight: 700, marginTop: 6 }}>
            {mesh.filter((m) => m.connected).length}/{mesh.length}
          </div>
          <div style={{ fontSize: 11.5, color: "var(--text-muted)" }}>Self-healing failover active</div>
        </div>
        <div className="card">
          <div className="section-label">
            <span>Latest Release</span>
            <Rocket size={14} color="var(--accent-amber)" />
          </div>
          <div style={{ fontSize: 24, fontWeight: 700, marginTop: 6 }}>v0.1.1</div>
          <div style={{ fontSize: 11.5, color: "var(--text-muted)" }}>Auto-increment SemVer (CON-193)</div>
        </div>
      </div>

      {/* Main Split: 3-Column Kanban + Activity & Mini-Graph */}
      <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 1.6fr) minmax(260px, 1fr)", gap: 16, flex: 1 }}>
        {/* 3-Column Kanban */}
        <section style={{ display: "grid", gridTemplateColumns: "repeat(3, minmax(0, 1fr))", gap: 12 }}>
          {columns.map((col) => (
            <div key={col.key} className="card" style={{ display: "flex", flexDirection: "column", gap: 8, background: "var(--bg-surface)" }}>
              <div className="section-label">
                <span>{col.title}</span>
                <span className={`pill ${col.badge}`}>{col.items.length}</span>
              </div>
              {col.items.map((item) => (
                <article
                  key={item.id}
                  className="card"
                  style={{ padding: 10, display: "flex", flexDirection: "column", gap: 6 }}
                >
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <span className="mono" style={{ fontSize: 11.5, fontWeight: 700, color: "var(--accent-amber)" }}>
                      #{item.id}
                    </span>
                    <button
                      aria-label={`Open #${item.id} in session`}
                      onClick={() => onOpenInSession(item)}
                      style={{ padding: "2px 6px", fontSize: 11 }}
                    >
                      <ArrowUpRight size={11} /> Session
                    </button>
                  </div>
                  <div style={{ fontWeight: 600, fontSize: 12.5 }}>{item.title}</div>
                  <div style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
                    {item.tags.map((t) => (
                      <span key={t} className="pill" style={{ fontSize: 10.5, padding: "1px 6px" }}>
                        {t}
                      </span>
                    ))}
                  </div>
                </article>
              ))}
            </div>
          ))}
        </section>

        {/* Right Column: Live Activity + Maps Mini-View */}
        <aside style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            <div className="section-label">
              <span>
                <Activity size={12} style={{ verticalAlign: "-2px", marginRight: 4 }} />
                Live Daemon Activity
              </span>
              <span className="pill emerald">Streaming</span>
            </div>
            <div style={{ display: "flex", flexDirection: "column", gap: 6, fontSize: 12 }}>
              <div style={{ color: "var(--text-secondary)" }}>
                <span className="mono" style={{ color: "var(--accent-emerald)" }}>[callback]</span> con243-u2 verified (Vitest 2/2)
              </div>
              <div style={{ color: "var(--text-secondary)" }}>
                <span className="mono" style={{ color: "var(--accent-amber)" }}>[release]</span> v0.1.1 published across 4 targets
              </div>
              <div style={{ color: "var(--text-secondary)" }}>
                <span className="mono" style={{ color: "var(--accent-cyan)" }}>[mesh]</span> windows joined Master linux (:40726)
              </div>
            </div>
          </div>

          <div className="card dot-canvas" style={{ display: "flex", flexDirection: "column", gap: 10, flex: 1 }}>
            <div className="section-label">
              <span>
                <GitBranch size={12} style={{ verticalAlign: "-2px", marginRight: 4 }} />
                Active Map · #310 CON-243
              </span>
              <button onClick={onOpenGraph} style={{ padding: "2px 8px", fontSize: 11 }}>
                Open Full Graph
              </button>
            </div>
            <svg viewBox="0 0 280 140" style={{ width: "100%", height: 140 }}>
              <path d="M 45 70 C 90 70, 95 28, 140 28" stroke="var(--accent-emerald)" strokeWidth="2" fill="none" />
              <path d="M 45 70 C 90 70, 95 70, 140 70" stroke="var(--accent-amber)" strokeWidth="2" fill="none" />
              <path d="M 45 70 C 90 70, 95 112, 140 112" stroke="var(--accent-cyan)" strokeWidth="2" fill="none" />
              <rect x="8" y="54" width="76" height="32" rx="8" fill="var(--bg-card)" stroke="var(--accent-amber)" />
              <text x="46" y="74" textAnchor="middle" fill="var(--text-primary)" fontSize="10" fontWeight="700">CON-243</text>
              <rect x="136" y="14" width="132" height="26" rx="6" fill="var(--bg-card)" stroke="var(--accent-emerald)" />
              <text x="202" y="31" textAnchor="middle" fill="var(--text-primary)" fontSize="9.5">U1 Bridge ✓</text>
              <rect x="136" y="57" width="132" height="26" rx="6" fill="var(--bg-card)" stroke="var(--accent-amber)" />
              <text x="202" y="74" textAnchor="middle" fill="var(--text-primary)" fontSize="9.5">U2 Workspace ✓</text>
              <rect x="136" y="100" width="132" height="26" rx="6" fill="var(--bg-card)" stroke="var(--accent-cyan)" />
              <text x="202" y="117" textAnchor="middle" fill="var(--text-primary)" fontSize="9.5">U3 Dashboard ●</text>
            </svg>
          </div>
        </aside>
      </div>
    </main>
  );
}
