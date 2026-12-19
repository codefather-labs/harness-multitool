import { useState } from "react";
import {
  CheckCircle2,
  Chrome,
  Database,
  Gamepad2,
  Monitor,
  Moon,
  Plus,
  Radio,
  RefreshCw,
  Sun,
  Trash2,
  Webhook,
} from "lucide-react";
import type { HookEventKind, HookScope, MeshNode, MessageHookItem } from "../lib/ipc";
import type { ThemePreference } from "../lib/theme";

export const SETTINGS_SECTIONS = [
  "Provider",
  "Tools",
  "Policy",
  "Memory",
  "Router",
  "Frontend",
  "Callbacks",
  "Telegram",
  "Voice",
  "Profiles",
  "Theme",
  "Behaviour",
  "Journal",
  "Chats",
  "Games",
  "Pipelines",
] as const;

export type SettingsSection = (typeof SETTINGS_SECTIONS)[number];

interface Props {
  themePreference: ThemePreference;
  onThemeChange: (pref: ThemePreference) => void;
  mesh: MeshNode[];
  hooks: MessageHookItem[];
  onCreateHook: (hook: MessageHookItem) => void;
  onDeleteHook: (name: string, scope: HookScope) => void;
  onTriggerOverlay: (kind: "permission" | "leave" | "plan-ask" | "chat-edit" | "room") => void;
  onShowAllToasts: () => void;
}

export function SettingsCenter({
  themePreference,
  onThemeChange,
  mesh,
  hooks,
  onCreateHook,
  onDeleteHook,
  onTriggerOverlay,
  onShowAllToasts,
}: Props) {
  const [section, setSection] = useState<SettingsSection>("Provider");
  const [promptLoad, setPromptLoad] = useState<"strong" | "medium" | "weak">("medium");
  const [storageBackend, setStorageBackend] = useState<"sqlite" | "postgres" | "neo4j">("sqlite");
  const [newHookName, setNewHookName] = useState("");
  const [newHookScope, setNewHookScope] = useState<HookScope>("session");
  const [newHookEvent, setNewHookEvent] = useState<HookEventKind>("pre-message");
  const [newHookText, setNewHookText] = useState("");

  const handleAddHook = (e: React.FormEvent) => {
    e.preventDefault();
    if (!newHookName.trim() || !newHookText.trim()) return;
    onCreateHook({
      name: newHookName.trim().toLowerCase().replace(/[^a-z0-9-_]/g, "-"),
      scope: newHookScope,
      event: newHookEvent,
      text: newHookText.trim(),
      enabled: true,
    });
    setNewHookName("");
    setNewHookText("");
  };

  return (
    <div style={{ flex: 1, display: "flex", minHeight: 0, overflow: "hidden" }}>
      {/* All 16 Settings Sections */}
      <aside className="sidebar" style={{ width: 210, minWidth: 210 }}>
        <div className="section-label">Settings (16)</div>
        <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
          {SETTINGS_SECTIONS.map((s) => (
            <button
              key={s}
              onClick={() => setSection(s)}
              style={{
                justifyContent: "flex-start",
                width: "100%",
                padding: "7px 10px",
                background: section === s ? "var(--accent-amber-soft)" : "transparent",
                borderColor: section === s ? "var(--accent-amber-border)" : "transparent",
                color: section === s ? "var(--accent-amber)" : "var(--text-secondary)",
                fontWeight: section === s ? 600 : 500,
              }}
            >
              {s}
            </button>
          ))}
        </div>
      </aside>

      {/* Active Settings Pane */}
      <main style={{ flex: 1, padding: 20, overflowY: "auto", display: "flex", flexDirection: "column", gap: 16 }}>
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 8 }}>
          <h2 style={{ margin: 0, fontSize: 19 }}>Settings · {section}</h2>
          <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
            <button onClick={() => onTriggerOverlay("permission")}>Preview Permission</button>
            <button onClick={() => onTriggerOverlay("leave")}>Preview Leave</button>
            <button onClick={() => onTriggerOverlay("chat-edit")}>Chat Editor</button>
            <button onClick={() => onTriggerOverlay("room")}>Orchestra Room</button>
            <button onClick={onShowAllToasts}>Preview All 8 Toasts</button>
          </div>
        </div>

        {section === "Provider" && (
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="section-label">Adapters & 3-Tier Prompt Load (CON-234)</div>
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
              {["Antigravity", "Claude Code", "Codex", "OpenCode", "Anthropic", "OpenAI", "Ollama"].map((a, idx) => (
                <span key={a} className={`pill ${idx === 0 ? "amber" : ""}`}>{a}</span>
              ))}
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
              <span>Prompt Load:</span>
              {(["strong", "medium", "weak"] as const).map((tier) => (
                <button
                  key={tier}
                  className={promptLoad === tier ? "primary" : ""}
                  onClick={() => setPromptLoad(tier)}
                >
                  {tier}
                </button>
              ))}
            </div>
          </div>
        )}

        {section === "Theme" && (
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="section-label">Appearance — Dark / Light / System (CON-243)</div>
            <div style={{ display: "flex", gap: 10 }}>
              <button className={themePreference === "dark" ? "primary" : ""} onClick={() => onThemeChange("dark")}>
                <Moon size={14} /> Dark (Obsidian Starlight)
              </button>
              <button className={themePreference === "light" ? "primary" : ""} onClick={() => onThemeChange("light")}>
                <Sun size={14} /> Light (Daylight Alabaster)
              </button>
              <button className={themePreference === "system" ? "primary" : ""} onClick={() => onThemeChange("system")}>
                <Monitor size={14} /> System
              </button>
            </div>
          </div>
        )}

        {section === "Telegram" && (
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="section-label">
              <span>Master-Slave Failover Mesh (CON-241)</span>
              <span className="pill emerald"><Radio size={11} /> Bot Online · &lt;200ms</span>
            </div>
            <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(210px, 1fr))", gap: 10 }}>
              {mesh.map((n) => (
                <div key={n.node} className="card" style={{ background: "var(--bg-elevated)" }}>
                  <div style={{ display: "flex", justifyContent: "space-between", marginBottom: 4 }}>
                    <strong className="mono">{n.node}</strong>
                    <span className={`pill ${n.role === "master" ? "emerald" : "cyan"}`}>
                      {n.role === "master" ? "Master" : `Candidate #${n.failoverRank ?? 1}`}
                    </span>
                  </div>
                  <div className="mono" style={{ fontSize: 11, color: "var(--text-muted)" }}>{n.url}</div>
                </div>
              ))}
            </div>
            <div className="mono" style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
              CLI: <code>multitool daemon start --master</code> · <code>multitool daemon start --slave 192.168.0.102</code>
            </div>
          </div>
        )}

        {section === "Tools" && (
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
            <div className="section-label">Chrome Extension Bridge (CON-233) & Cross-Delegate MCP Sync (CON-237)</div>
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
              <span style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
                <Chrome size={15} color="var(--accent-emerald)" /> Multitool Chrome Extension v0.2.0 · Connected
              </span>
              <button className="emerald"><RefreshCw size={12} /> Sync 4 Delegates</button>
            </div>
          </div>
        )}

        {section === "Journal" && (
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="section-label">Storage Backend (CON-231) & Issue Trackers (CON-143)</div>
            <div style={{ display: "flex", gap: 8 }}>
              {(["sqlite", "postgres", "neo4j"] as const).map((b) => (
                <button key={b} className={storageBackend === b ? "primary" : ""} onClick={() => setStorageBackend(b)}>
                  <Database size={12} /> {b.toUpperCase()}
                </button>
              ))}
            </div>
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
              {["GitHub Issues", "ClickUp", "Jira Cloud", "Asana"].map((t) => (
                <span key={t} className="pill emerald"><CheckCircle2 size={11} /> {t}</span>
              ))}
            </div>
          </div>
        )}

        {section === "Games" && (
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            <div className="section-label">
              <span>Agent Games — Texas Hold&apos;em Lobby (ADR 0029)</span>
              <Gamepad2 size={14} color="var(--accent-amber)" />
            </div>
            <div className="mono" style={{ fontSize: 12.5 }}>
              Table #4 · Seats: multitool-arch, skyrim-dev, reviewer · Board: A♠ K♦ Q♣ 7♥ · Pot: 420
            </div>
          </div>
        )}

        {/* Always-accessible Behavioral Protocol & Message Hooks Manager (CON-242) */}
        <section className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          <div className="section-label">
            <span>
              <Webhook size={12} style={{ verticalAlign: "-2px", marginRight: 4 }} />
              Behavioral Protocol & Message Hooks (CON-242)
            </span>
            <span className="pill amber">{hooks.length} active</span>
          </div>

          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            {hooks.map((h) => (
              <div
                key={`${h.scope}-${h.name}`}
                className="card"
                style={{
                  padding: "8px 10px",
                  background: "var(--bg-elevated)",
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 10,
                }}
              >
                <div>
                  <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                    <strong className="mono">{h.name}</strong>
                    <span className="pill amber">{h.scope}</span>
                    <span className="pill cyan">{h.event}</span>
                  </div>
                  <div style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 2 }}>
                    {h.protocol ? `protocol: ${h.protocol}` : ""} {h.text ?? ""}
                  </div>
                </div>
                <button
                  aria-label={`Delete hook ${h.name}`}
                  className="danger"
                  onClick={() => onDeleteHook(h.name, h.scope)}
                >
                  <Trash2 size={12} />
                </button>
              </div>
            ))}
          </div>

          <form onSubmit={handleAddHook} style={{ display: "grid", gridTemplateColumns: "150px 110px 130px 1fr auto", gap: 8 }}>
            <input
              aria-label="New hook name"
              placeholder="hook-name"
              value={newHookName}
              onChange={(e) => setNewHookName(e.target.value)}
            />
            <select aria-label="New hook scope" value={newHookScope} onChange={(e) => setNewHookScope(e.target.value as HookScope)}>
              <option value="session">session</option>
              <option value="project">project</option>
              <option value="global">global</option>
            </select>
            <select aria-label="New hook event" value={newHookEvent} onChange={(e) => setNewHookEvent(e.target.value as HookEventKind)}>
              <option value="pre-message">pre-message</option>
              <option value="post-message">post-message</option>
            </select>
            <input
              aria-label="New hook instruction"
              placeholder="Instruction text or protocol note…"
              value={newHookText}
              onChange={(e) => setNewHookText(e.target.value)}
            />
            <button type="submit" className="primary">
              <Plus size={13} /> Add Hook
            </button>
          </form>
        </section>
      </main>
    </div>
  );
}
