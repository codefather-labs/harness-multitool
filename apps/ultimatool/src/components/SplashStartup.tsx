import { useState } from "react";
import { Play, Plus, Search, Settings, ShieldCheck, Sparkles, Radio } from "lucide-react";
import { UltimatoolLogo } from "./UltimatoolLogo";
import type { RecentSession } from "../lib/ipc";

const SLIDES = [
  {
    title: "Native Project Dashboard",
    desc: "Live Journal Kanban, Mind Maps, Plan Flowcharts, and active agent metrics embedded right inside Harness Ultimatool — zero browser tab required.",
    tag: "CON-243 · Built-In",
  },
  {
    title: "Behavioral Protocol Message Hooks",
    desc: "Attach behavioral protocols (.md) or inline instructions to pre-message & post-message hooks across session, project, or global scope.",
    tag: "CON-242 · Active",
  },
  {
    title: "Self-Healing Failover Mesh & Telegram",
    desc: "Master-Slave WebSocket mesh across Linux, macOS, and Windows with deterministic failover promotion and <200 ms Telegram routing.",
    tag: "CON-241 · Live",
  },
];

interface Props {
  sessions: RecentSession[];
  meshSummary: string;
  onOpenWorkspace: (sessionId?: string) => void;
  onOpenSettings: () => void;
}

export function SplashStartup({ sessions, meshSummary, onOpenWorkspace, onOpenSettings }: Props) {
  const [slide, setSlide] = useState(0);
  const [filter, setFilter] = useState("");
  const current = SLIDES[slide];

  const filtered = sessions.filter(
    (s) =>
      s.title.toLowerCase().includes(filter.toLowerCase()) ||
      s.adapter.toLowerCase().includes(filter.toLowerCase()) ||
      s.project.toLowerCase().includes(filter.toLowerCase())
  );

  return (
    <div
      className="dot-canvas"
      style={{
        flex: 1,
        display: "grid",
        gridTemplateColumns: "minmax(340px, 44%) 1fr",
        gap: 24,
        padding: 28,
        overflowY: "auto",
      }}
    >
      {/* Left Hero + Feature Slideshow (CON-224) */}
      <section style={{ display: "flex", flexDirection: "column", justifyContent: "space-between", gap: 20 }}>
        <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
          <div style={{ display: "flex", alignItems: "center", gap: 14 }}>
            <UltimatoolLogo size={58} />
            <div>
              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <h1 style={{ margin: 0, fontSize: 24, letterSpacing: "-0.02em" }}>Harness Ultimatool</h1>
                <span className="pill amber">v0.1.1</span>
              </div>
              <div style={{ color: "var(--text-secondary)", fontSize: 13 }}>
                Your Constellation of Autonomous Agents
              </div>
            </div>
          </div>

          <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
            <span className="pill emerald">
              <Radio size={12} /> {meshSummary}
            </span>
            <span className="pill">Profile: default</span>
          </div>

          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
              <span className="pill cyan">
                <Sparkles size={12} /> {current.tag}
              </span>
              <div style={{ display: "flex", gap: 6 }}>
                {SLIDES.map((s, idx) => (
                  <button
                    key={s.title}
                    aria-label={`Slide ${idx + 1}`}
                    onClick={() => setSlide(idx)}
                    style={{
                      width: 24,
                      height: 6,
                      padding: 0,
                      borderRadius: 99,
                      background: idx === slide ? "var(--accent-amber)" : "var(--border-strong)",
                      borderColor: "transparent",
                    }}
                  />
                ))}
              </div>
            </div>
            <h2 style={{ margin: 0, fontSize: 16 }}>{current.title}</h2>
            <p style={{ margin: 0, color: "var(--text-secondary)" }}>{current.desc}</p>
          </div>

          <div style={{ display: "flex", gap: 10, flexWrap: "wrap" }}>
            <button className="primary" onClick={() => onOpenWorkspace()}>
              <Plus size={14} /> Open Workspace
            </button>
            <button onClick={() => onOpenWorkspace()}>
              <ShieldCheck size={14} /> Open Protocol
            </button>
            <button onClick={onOpenSettings}>
              <Settings size={14} /> Settings
            </button>
          </div>
        </div>

        <div style={{ fontSize: 12, color: "var(--text-muted)" }}>
          All 5 adapters connected via shared <span className="mono">multitool-daemon</span>: Antigravity · Claude Code · Codex · OpenCode · Ollama
        </div>
      </section>

      {/* Right Recent Sessions */}
      <section className="card" style={{ display: "flex", flexDirection: "column", gap: 12, minHeight: 0 }}>
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
          <span className="section-label">Recent Sessions & Projects</span>
          <div style={{ position: "relative", width: 220 }}>
            <Search size={13} style={{ position: "absolute", left: 9, top: 9, color: "var(--text-muted)" }} />
            <input
              aria-label="Filter recent sessions"
              placeholder="Filter sessions or adapters…"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              style={{ width: "100%", paddingLeft: 28 }}
            />
          </div>
        </div>

        <div style={{ display: "flex", flexDirection: "column", gap: 8, overflowY: "auto", flex: 1 }}>
          {filtered.map((s) => (
            <div
              key={s.id}
              className="card"
              style={{
                padding: "10px 12px",
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: 10,
                background: "var(--bg-elevated)",
              }}
            >
              <div style={{ minWidth: 0 }}>
                <div style={{ fontWeight: 600, display: "flex", alignItems: "center", gap: 8 }}>
                  <span>{s.title}</span>
                  <span className="pill">{s.adapter}</span>
                </div>
                <div className="mono" style={{ fontSize: 11.5, color: "var(--text-muted)", marginTop: 2 }}>
                  {s.project} · {s.model} · {s.messages} msgs · {s.updatedAt}
                </div>
              </div>
              <button onClick={() => onOpenWorkspace(s.id)}>
                <Play size={12} /> Resume
              </button>
            </div>
          ))}
        </div>
      </section>
    </div>
  );
}
