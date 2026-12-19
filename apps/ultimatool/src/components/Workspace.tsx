import { useState } from "react";
import {
  CheckCircle2,
  Cpu,
  GitBranch,
  Plus,
  Send,
  Shield,
  SlidersHorizontal,
  Sparkles,
  Terminal,
  Webhook,
  XCircle,
} from "lucide-react";
import type {
  ActiveMode,
  AdapterKind,
  JournalItem,
  MeshNode,
  MessageHookItem,
  TabSession,
  VerifierGateStatus,
} from "../lib/ipc";

const ADAPTERS: AdapterKind[] = ["Antigravity", "Claude Code", "Codex", "OpenCode", "Ollama"];

interface Props {
  tabs: TabSession[];
  activeTabId: string;
  mesh: MeshNode[];
  hooks: MessageHookItem[];
  journal: JournalItem[];
  verifierGate?: VerifierGateStatus;
  onSelectTab: (id: string) => void;
  onNewTab: () => void;
  onSendPrompt: (tabId: string, text: string) => void;
  onModeChange: (tabId: string, mode: ActiveMode) => void;
  onAdapterChange: (tabId: string, adapter: AdapterKind) => void;
  onProtocolAction: (tabId: string, itemId: string, approved: boolean) => void;
  onOpenHooksSettings: () => void;
}

export function Workspace({
  tabs,
  activeTabId,
  mesh,
  hooks,
  journal,
  verifierGate,
  onSelectTab,
  onNewTab,
  onSendPrompt,
  onModeChange,
  onAdapterChange,
  onProtocolAction,
  onOpenHooksSettings,
}: Props) {
  const [draft, setDraft] = useState("");
  const [showInspector, setShowInspector] = useState(true);
  const activeTab = tabs.find((t) => t.id === activeTabId) ?? tabs[0];

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = draft.trim();
    if (!trimmed || !activeTab) return;
    onSendPrompt(activeTab.id, trimmed);
    setDraft("");
  };

  return (
    <div style={{ flex: 1, display: "flex", minHeight: 0, overflow: "hidden" }}>
      {/* Left Sessions & Mesh Sidebar */}
      <aside className="sidebar">
        <div className="section-label">
          <span>Open Sessions</span>
          <button aria-label="New tab" onClick={onNewTab} style={{ padding: "2px 6px" }}>
            <Plus size={12} />
          </button>
        </div>
        <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
          {tabs.map((tab) => {
            const active = tab.id === activeTab?.id;
            return (
              <button
                key={tab.id}
                onClick={() => onSelectTab(tab.id)}
                style={{
                  justifyContent: "space-between",
                  width: "100%",
                  padding: "8px 10px",
                  background: active ? "var(--accent-amber-soft)" : "var(--bg-elevated)",
                  borderColor: active ? "var(--accent-amber-border)" : "var(--border-subtle)",
                  textAlign: "left",
                }}
              >
                <div style={{ minWidth: 0 }}>
                  <div style={{ fontWeight: 600, color: "var(--text-primary)", display: "flex", alignItems: "center", gap: 5 }}>
                    <span>{tab.title}</span>
                    {tab.isVerifier && (
                      <span className="pill amber" data-testid="verifier-tab-badge" style={{ fontSize: 9.5, padding: "1px 5px" }}>
                        VERIFIER
                      </span>
                    )}
                  </div>
                  <div style={{ fontSize: 11, color: "var(--text-muted)" }}>
                    {tab.adapter} · {tab.node}
                  </div>
                </div>
                <span className={`pill ${tab.mode === "debug" ? "emerald" : tab.mode === "plan" ? "amber" : ""}`}>
                  {tab.mode.toUpperCase()}
                </span>
              </button>
            );
          })}
        </div>

        <div className="section-label" style={{ marginTop: 6 }}>
          <span>Active Hooks ({hooks.length})</span>
          <button onClick={onOpenHooksSettings} style={{ padding: "2px 6px", fontSize: 11 }}>
            Manage
          </button>
        </div>
        <div style={{ display: "flex", flexDirection: "column", gap: 5 }}>
          {hooks.map((h) => (
            <div
              key={`${h.scope}-${h.name}`}
              style={{
                padding: "6px 8px",
                borderRadius: 7,
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-subtle)",
                fontSize: 11.5,
              }}
            >
              <div style={{ fontWeight: 600, display: "flex", justifyContent: "space-between" }}>
                <span>{h.name}</span>
                <span className="mono" style={{ color: "var(--accent-amber)" }}>[{h.scope}]</span>
              </div>
              <div style={{ color: "var(--text-muted)", fontSize: 11 }}>{h.event}</div>
            </div>
          ))}
        </div>

        <div className="section-label" style={{ marginTop: 6 }}>
          <span>Agents Mesh</span>
        </div>
        <div style={{ display: "flex", flexDirection: "column", gap: 5 }}>
          {mesh.map((m) => (
            <div
              key={m.node}
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                padding: "6px 8px",
                borderRadius: 7,
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-subtle)",
                fontSize: 12,
              }}
            >
              <span className="mono">{m.node}</span>
              <span className={`pill ${m.role === "master" ? "emerald" : "cyan"}`}>
                {m.role === "master" ? "Master" : `Slave #${m.failoverRank ?? 1}`}
              </span>
            </div>
          ))}
        </div>
      </aside>

      {/* Center Conversation Stream & Docked Composer */}
      <section style={{ flex: 1, display: "flex", flexDirection: "column", minWidth: 0 }}>
        {/* Active Tab Control Bar */}
        {activeTab && (
          <div
            style={{
              padding: "8px 14px",
              borderBottom: "1px solid var(--border-subtle)",
              background: "var(--bg-elevated)",
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 10,
              flexWrap: "wrap",
            }}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              <Terminal size={14} color="var(--accent-amber)" />
              <strong>{activeTab.title}</strong>
              <span className="mono" style={{ fontSize: 11.5, color: "var(--text-muted)" }}>
                {activeTab.project}
              </span>
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              <select
                aria-label="Select adapter"
                value={activeTab.adapter}
                onChange={(e) => onAdapterChange(activeTab.id, e.target.value as AdapterKind)}
              >
                {ADAPTERS.map((a) => (
                  <option key={a} value={a}>
                    {a}
                  </option>
                ))}
              </select>
              {(["plan", "debug", "protocol"] as ActiveMode[]).map((m) => (
                <button
                  key={m}
                  onClick={() => onModeChange(activeTab.id, activeTab.mode === m ? "normal" : m)}
                  className={activeTab.mode === m ? "primary" : ""}
                  style={{ padding: "4px 9px", fontSize: 11.5 }}
                >
                  {m.toUpperCase()}
                </button>
              ))}
              <button
                aria-label="Toggle inspector"
                onClick={() => setShowInspector((s) => !s)}
                style={{ padding: "4px 8px" }}
              >
                <SlidersHorizontal size={13} />
              </button>
            </div>
          </div>
        )}

        {/* Transcript Items */}
        <div
          style={{
            flex: 1,
            overflowY: "auto",
            padding: 16,
            display: "flex",
            flexDirection: "column",
            gap: 12,
          }}
        >
          {activeTab?.items.map((item) => {
            if (item.kind === "hook") {
              return (
                <article key={item.id} className="hook-card" data-testid="hook-card">
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", marginBottom: 4 }}>
                    <span style={{ fontWeight: 700, color: "var(--accent-amber)", display: "inline-flex", alignItems: "center", gap: 6 }}>
                      <Webhook size={13} /> HOOK · {item.eventName} · {item.title} [{item.scope}]
                    </span>
                    <span className="mono" style={{ fontSize: 11, color: "var(--text-muted)" }}>{item.time}</span>
                  </div>
                  <div style={{ fontSize: 13 }}>{item.text}</div>
                </article>
              );
            }
            if (item.kind === "callback") {
              return (
                <article key={item.id} className="callback-card" data-testid="callback-card">
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", marginBottom: 4 }}>
                    <span style={{ fontWeight: 700, color: "var(--accent-emerald)", display: "inline-flex", alignItems: "center", gap: 6 }}>
                      <CheckCircle2 size={13} /> CALLBACK · {item.title}
                    </span>
                    <span className="pill emerald">{item.status}</span>
                  </div>
                  <div className="mono" style={{ fontSize: 12 }}>{item.text}</div>
                </article>
              );
            }
            if (item.kind === "protocol") {
              return (
                <article key={item.id} className="protocol-card" data-testid="protocol-card">
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", marginBottom: 6 }}>
                    <span style={{ fontWeight: 700, display: "inline-flex", alignItems: "center", gap: 6 }}>
                      <Shield size={14} color="var(--accent-amber)" /> PROTOCOL · {item.title}
                    </span>
                    <span className="pill amber">{item.status}</span>
                  </div>
                  <p style={{ margin: "0 0 10px", color: "var(--text-secondary)" }}>{item.text}</p>
                  {item.status === "AWAITING APPROVAL" && (
                    <div style={{ display: "flex", gap: 8 }}>
                      <button className="emerald" onClick={() => onProtocolAction(activeTab.id, item.id, true)}>
                        <CheckCircle2 size={13} /> Approve Protocol
                      </button>
                      <button className="danger" onClick={() => onProtocolAction(activeTab.id, item.id, false)}>
                        <XCircle size={13} /> Deny
                      </button>
                    </div>
                  )}
                </article>
              );
            }
            const isUser = item.kind === "user";
            return (
              <article
                key={item.id}
                className="card"
                style={{
                  background: isUser ? "var(--bg-elevated)" : "var(--bg-card)",
                  borderLeft: isUser ? "3px solid var(--accent-cyan)" : "3px solid var(--border-strong)",
                }}
              >
                <div style={{ display: "flex", justifyContent: "space-between", marginBottom: 4, fontSize: 11.5, color: "var(--text-muted)" }}>
                  <strong style={{ color: isUser ? "var(--accent-cyan)" : "var(--text-primary)" }}>
                    {isUser ? "You" : `${activeTab.title} (${activeTab.adapter})`}
                  </strong>
                  <span className="mono">{item.time}</span>
                </div>
                <div>{item.text}</div>
                {item.diff && (
                  <pre className="diff-block mono">
                    {item.diff.map((line, idx) => (
                      <div
                        key={idx}
                        className={line.startsWith("+") ? "diff-add" : line.startsWith("-") ? "diff-del" : ""}
                      >
                        {line}
                      </div>
                    ))}
                  </pre>
                )}
              </article>
            );
          })}
        </div>

        {/* Docked Composer */}
        <form
          onSubmit={handleSubmit}
          style={{
            padding: 12,
            borderTop: "1px solid var(--border-subtle)",
            background: "var(--bg-surface)",
            display: "flex",
            flexDirection: "column",
            gap: 8,
          }}
        >
          <div style={{ display: "flex", gap: 6 }}>
            <button type="button" onClick={() => setDraft("/plan ")} style={{ padding: "2px 8px", fontSize: 11.5 }}>
              /plan
            </button>
            <button type="button" onClick={() => setDraft("/debug ")} style={{ padding: "2px 8px", fontSize: 11.5 }}>
              /debug
            </button>
            <button type="button" onClick={() => setDraft("/protocol ")} style={{ padding: "2px 8px", fontSize: 11.5 }}>
              /protocol
            </button>
            <span className="pill" style={{ marginLeft: "auto" }}>
              <Cpu size={11} /> {activeTab?.model}
            </span>
          </div>
          <div style={{ display: "flex", gap: 8 }}>
            <input
              aria-label="Message composer"
              placeholder="Ask Harness Ultimatool, run a protocol, or attach a behavioral hook…"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              style={{ flex: 1 }}
            />
            <button type="submit" className="primary">
              <Send size={13} /> Send
            </button>
          </div>
        </form>
      </section>

      {/* Right Collapsible Mind Map + Verifier Gate + Journal Inspector */}
      {showInspector && (
        <aside className="inspector">
          {verifierGate && verifierGate.active && (
            <div
              className="card"
              data-testid="verifier-gate-card"
              style={{
                padding: 10,
                fontSize: 12,
                borderColor:
                  verifierGate.phase === "approved"
                    ? "var(--accent-emerald)"
                    : verifierGate.phase === "rework_requested"
                      ? "var(--accent-rose)"
                      : "var(--accent-amber-border)",
                background: "var(--bg-elevated)",
                marginBottom: 8,
              }}
            >
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: 6 }}>
                <span style={{ fontWeight: 700, display: "flex", alignItems: "center", gap: 5 }}>
                  <Shield size={13} color="var(--accent-amber)" />
                  VERIFY GATE · R{Math.max(1, verifierGate.round)}
                </span>
                <span
                  className={`pill ${
                    verifierGate.phase === "approved"
                      ? "emerald"
                      : verifierGate.phase === "rework_requested"
                        ? "rose"
                        : "amber"
                  }`}
                >
                  {verifierGate.phase.replace("_", " ").toUpperCase()}
                </span>
              </div>
              <div style={{ fontSize: 11.5, color: "var(--text-secondary)", marginBottom: 4 }}>
                Sibling Verifier: <span className="mono" style={{ fontWeight: 600 }}>{verifierGate.verifier_nick}</span>
                {verifierGate.protocol ? ` · protocol: ${verifierGate.protocol}` : ""}
              </div>
              {verifierGate.defects && (
                <div style={{ fontSize: 11.5, color: "var(--accent-rose)", marginBottom: 4 }}>
                  Defects: {verifierGate.defects}
                </div>
              )}
              <div style={{ fontSize: 11, color: "var(--text-muted)" }}>
                CON-244 · Exclusive close handle locked to Verifier (`pipeline_verify_approve`)
              </div>
            </div>
          )}

          <div className="section-label">
            <span>
              <GitBranch size={12} style={{ verticalAlign: "-2px", marginRight: 4 }} />
              Live Mind Map · #310
            </span>
            <span className="pill amber">CON-243</span>
          </div>
          <div className="card dot-canvas" style={{ padding: 10, fontSize: 12 }}>
            <div style={{ fontWeight: 700, marginBottom: 6 }}>Harness Ultimatool</div>
            <div style={{ display: "flex", flexDirection: "column", gap: 4, paddingLeft: 10, borderLeft: "1px solid var(--accent-amber-border)" }}>
              <div style={{ color: "var(--accent-emerald)" }}>✓ U1 · crates/desktop-bridge</div>
              <div style={{ color: "var(--accent-amber)" }}>● U2 · Themes, Splash & Workspace</div>
              <div style={{ color: "var(--text-muted)" }}>○ U3 · Native Dashboard & Graph</div>
              <div style={{ color: "var(--text-muted)" }}>○ U4 · Overlays & 16-Tab Settings</div>
              <div style={{ color: "var(--text-muted)" }}>○ U5 · Release CI & Docs</div>
            </div>
          </div>

          <div className="section-label" style={{ marginTop: 4 }}>
            <span>
              <Sparkles size={12} style={{ verticalAlign: "-2px", marginRight: 4 }} />
              Recent Journal
            </span>
          </div>
          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            {journal.slice(0, 4).map((entry) => (
              <div key={entry.id} className="card" style={{ padding: "8px 10px", background: "var(--bg-elevated)" }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: 3 }}>
                  <span className="mono" style={{ fontSize: 11.5, fontWeight: 700 }}>#{entry.id}</span>
                  <span className={`pill ${entry.status === "verified" ? "emerald" : entry.status === "in_progress" ? "amber" : ""}`}>
                    {entry.status}
                  </span>
                </div>
                <div style={{ fontSize: 12, fontWeight: 600 }}>{entry.title}</div>
              </div>
            ))}
          </div>
        </aside>
      )}
    </div>
  );
}
