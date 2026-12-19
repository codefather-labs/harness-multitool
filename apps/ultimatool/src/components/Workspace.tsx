import { useState, type FormEvent } from "react";
import {
  FolderOpen,
  MessageSquare,
  PanelRight,
  Plus,
  Send,
  Shield,
  Trash2,
  X,
} from "lucide-react";
import {
  ADAPTER_MODELS,
  type ActiveMode,
  type AdapterKind,
  type ChatSession,
  type JournalItem,
  type MessageHookItem,
  type OpenedProject,
  type VerifierGateStatus,
} from "../lib/ipc";
import { UltimatoolLogo } from "./UltimatoolLogo";

const ADAPTERS: AdapterKind[] = ["Antigravity", "Claude Code", "Codex", "OpenCode", "Ollama"];

interface Props {
  chats: ChatSession[];
  activeChatId: string;
  projects: OpenedProject[];
  activeProject: OpenedProject | null;
  hooks: MessageHookItem[];
  journal: JournalItem[];
  verifierGate?: VerifierGateStatus;
  onSelectChat: (id: string) => void;
  onNewChat: () => void;
  onDeleteChat: (id: string) => void;
  onOpenProject: () => void;
  onSelectProject: (root: string | null) => void;
  onCloseProject: (root: string) => void;
  onSendMessage: (chatId: string, text: string) => void;
  onAdapterChange: (chatId: string, adapter: AdapterKind) => void;
  onModeChange: (chatId: string, mode: ActiveMode) => void;
}

export function Workspace({
  chats,
  activeChatId,
  projects,
  activeProject,
  hooks,
  journal,
  verifierGate,
  onSelectChat,
  onNewChat,
  onDeleteChat,
  onOpenProject,
  onSelectProject,
  onCloseProject,
  onSendMessage,
  onAdapterChange,
  onModeChange,
}: Props) {
  const [draft, setDraft] = useState("");
  const [showInspector, setShowInspector] = useState(false);

  const activeChat = chats.find((c) => c.id === activeChatId) ?? chats[0];

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    const trimmed = draft.trim();
    if (!trimmed || !activeChat) return;
    onSendMessage(activeChat.id, trimmed);
    setDraft("");
  };

  return (
    <div style={{ flex: 1, display: "flex", minHeight: 0, overflow: "hidden" }}>
      {/* Clean Classic LLM Left Sidebar */}
      <aside
        style={{
          width: 256,
          minWidth: 256,
          borderRight: "1px solid var(--border-subtle)",
          background: "var(--bg-surface)",
          display: "flex",
          flexDirection: "column",
          padding: 12,
          gap: 14,
          overflowY: "auto",
        }}
      >
        <div style={{ display: "flex", gap: 6 }}>
          <button
            className="primary"
            style={{ flex: 1, justifyContent: "center" }}
            onClick={onNewChat}
          >
            <Plus size={14} /> New Chat
          </button>
          <button
            onClick={onOpenProject}
            title="Open a local project folder (.harness or any directory)"
            aria-label="Open Project"
          >
            <FolderOpen size={14} />
          </button>
        </div>

        {/* Opened Projects (.harness contract) */}
        <div>
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              fontSize: 11,
              fontWeight: 700,
              letterSpacing: "0.06em",
              color: "var(--text-muted)",
              textTransform: "uppercase",
              marginBottom: 6,
              padding: "0 4px",
            }}
          >
            <span>Projects</span>
            <button
              onClick={onOpenProject}
              style={{ padding: "2px 6px", fontSize: 11 }}
            >
              Open…
            </button>
          </div>
          {projects.length === 0 ? (
            <div
              style={{
                padding: "10px",
                borderRadius: 8,
                border: "1px dashed var(--border-strong)",
                fontSize: 12,
                color: "var(--text-muted)",
                lineHeight: 1.45,
              }}
            >
              No project attached. Click <strong>Open…</strong> to connect any folder or <code>.harness</code> workspace.
            </div>
          ) : (
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              {projects.map((p) => {
                const isActive = activeProject?.root === p.root;
                return (
                  <div
                    key={p.root}
                    style={{
                      display: "flex",
                      alignItems: "center",
                      gap: 4,
                      padding: "6px 8px",
                      borderRadius: 8,
                      border: `1px solid ${isActive ? "var(--accent-amber-border)" : "transparent"}`,
                      background: isActive ? "var(--accent-amber-soft)" : "transparent",
                    }}
                  >
                    <button
                      onClick={() => onSelectProject(isActive ? null : p.root)}
                      style={{
                        flex: 1,
                        border: "none",
                        background: "transparent",
                        padding: 0,
                        justifyContent: "flex-start",
                        minWidth: 0,
                        textAlign: "left",
                      }}
                    >
                      <FolderOpen size={13} style={{ flexShrink: 0 }} />
                      <span
                        style={{
                          overflow: "hidden",
                          textOverflow: "ellipsis",
                          whiteSpace: "nowrap",
                          fontWeight: isActive ? 600 : 500,
                        }}
                      >
                        {p.name}
                      </span>
                      {p.has_harness && (
                        <span className="pill emerald" style={{ fontSize: 9.5, padding: "1px 5px", marginLeft: "auto" }}>
                          .harness
                        </span>
                      )}
                    </button>
                    <button
                      aria-label={`Close project ${p.name}`}
                      onClick={() => onCloseProject(p.root)}
                      style={{ border: "none", background: "transparent", padding: 2, color: "var(--text-muted)" }}
                    >
                      <X size={12} />
                    </button>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        {/* Chats List */}
        <div style={{ flex: 1, minHeight: 0, display: "flex", flexDirection: "column" }}>
          <div
            style={{
              fontSize: 11,
              fontWeight: 700,
              letterSpacing: "0.06em",
              color: "var(--text-muted)",
              textTransform: "uppercase",
              marginBottom: 6,
              padding: "0 4px",
            }}
          >
            Chats
          </div>
          <div style={{ display: "flex", flexDirection: "column", gap: 4, overflowY: "auto" }}>
            {chats.map((chat) => {
              const selected = chat.id === activeChat?.id;
              return (
                <div
                  key={chat.id}
                  style={{
                    display: "flex",
                    alignItems: "center",
                    gap: 4,
                    padding: "6px 8px",
                    borderRadius: 8,
                    border: `1px solid ${selected ? "var(--border-strong)" : "transparent"}`,
                    background: selected ? "var(--bg-elevated)" : "transparent",
                  }}
                >
                  <button
                    onClick={() => onSelectChat(chat.id)}
                    style={{
                      flex: 1,
                      border: "none",
                      background: "transparent",
                      padding: 0,
                      justifyContent: "flex-start",
                      minWidth: 0,
                      textAlign: "left",
                    }}
                  >
                    <MessageSquare size={13} style={{ flexShrink: 0, color: "var(--text-muted)" }} />
                    <span
                      style={{
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                        fontWeight: selected ? 600 : 400,
                      }}
                    >
                      {chat.title}
                    </span>
                  </button>
                  {chats.length > 1 && (
                    <button
                      aria-label={`Delete chat ${chat.title}`}
                      onClick={() => onDeleteChat(chat.id)}
                      style={{ border: "none", background: "transparent", padding: 2, color: "var(--text-muted)" }}
                    >
                      <Trash2 size={12} />
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      </aside>

      {/* Main Classic LLM Chat Column */}
      <section style={{ flex: 1, display: "flex", flexDirection: "column", minWidth: 0, minHeight: 0 }}>
        {/* Minimal Top Controls */}
        <div
          style={{
            height: 46,
            padding: "0 18px",
            borderBottom: "1px solid var(--border-subtle)",
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 10,
            background: "var(--bg-app)",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <select
              aria-label="Select adapter"
              value={activeChat?.adapter ?? "Antigravity"}
              onChange={(e) => activeChat && onAdapterChange(activeChat.id, e.target.value as AdapterKind)}
              style={{ padding: "5px 10px", fontSize: 12.5, fontWeight: 600 }}
            >
              {ADAPTERS.map((a) => (
                <option key={a} value={a}>
                  {a} · {ADAPTER_MODELS[a]}
                </option>
              ))}
            </select>
            {activeProject && (
              <span className="pill" title={activeProject.root}>
                <FolderOpen size={11} /> {activeProject.name}
                {activeProject.has_harness ? " (.harness)" : ""}
              </span>
            )}
          </div>

          <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
            {(["chat", "plan", "debug"] as ActiveMode[]).map((m) => (
              <button
                key={m}
                className={activeChat?.mode === m ? "primary" : ""}
                onClick={() => activeChat && onModeChange(activeChat.id, m)}
                style={{ padding: "4px 10px", fontSize: 12, textTransform: "capitalize" }}
              >
                {m}
              </button>
            ))}
            <button
              aria-label="Toggle project inspector"
              onClick={() => setShowInspector((v) => !v)}
              title="Toggle .harness inspector"
              style={{ padding: "5px 8px" }}
            >
              <PanelRight size={14} />
            </button>
          </div>
        </div>

        {/* Messages or Classic Empty State */}
        <div style={{ flex: 1, overflowY: "auto", padding: "24px 20px", display: "flex", flexDirection: "column" }}>
          {!activeChat || activeChat.messages.length === 0 ? (
            <div className="empty-state chat-column">
              <UltimatoolLogo size={44} />
              <h2 style={{ margin: "6px 0 0", fontSize: 22, fontWeight: 700, letterSpacing: "-0.02em" }}>
                What would you like to build?
              </h2>
              <p style={{ margin: 0, maxWidth: 480, color: "var(--text-secondary)", fontSize: 13.5 }}>
                {activeProject
                  ? `Connected to ${activeProject.name}${activeProject.has_harness ? " with .harness context" : ""}. Start chatting with ${activeChat?.adapter}.`
                  : "Start a conversation right away, or click Open Project to connect any local folder or .harness workspace."}
              </p>
              <div style={{ display: "flex", flexWrap: "wrap", justifyContent: "center", gap: 8, marginTop: 10 }}>
                <button type="button" onClick={() => setDraft("Explain the architecture of this project")}>
                  Explain architecture
                </button>
                <button type="button" onClick={() => setDraft("Plan a new feature step by step")}>
                  Plan a feature
                </button>
                {!activeProject && (
                  <button type="button" onClick={onOpenProject}>
                    <FolderOpen size={13} /> Open Project…
                  </button>
                )}
              </div>
            </div>
          ) : (
            <div className="chat-column" style={{ display: "flex", flexDirection: "column", gap: 18 }}>
              {activeChat.messages.map((msg) => (
                <div
                  key={msg.id}
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    alignItems: msg.role === "user" ? "flex-end" : "flex-start",
                  }}
                >
                  <div
                    style={{
                      maxWidth: msg.role === "user" ? "82%" : "100%",
                      padding: msg.role === "user" ? "10px 14px" : "12px 16px",
                      borderRadius: 12,
                      background: msg.role === "user" ? "var(--bg-elevated)" : "var(--bg-card)",
                      border: `1px solid ${msg.role === "user" ? "var(--border-strong)" : "var(--border-subtle)"}`,
                      whiteSpace: "pre-wrap",
                      lineHeight: 1.55,
                    }}
                  >
                    <div
                      style={{
                        fontSize: 11,
                        color: "var(--text-muted)",
                        marginBottom: 4,
                        display: "flex",
                        justifyContent: "space-between",
                        gap: 12,
                      }}
                    >
                      <strong>{msg.role === "user" ? "You" : msg.meta ?? activeChat.adapter}</strong>
                      <span>{msg.time}</span>
                    </div>
                    <div>{msg.text}</div>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        {/* Classic Bottom Composer */}
        <div style={{ padding: "0 20px 18px" }}>
          <form onSubmit={handleSubmit} className="chat-column composer-box">
            <input
              aria-label="Message composer"
              placeholder={
                activeProject
                  ? `Message ${activeChat?.adapter ?? "assistant"} in ${activeProject.name}…`
                  : `Message ${activeChat?.adapter ?? "assistant"}…`
              }
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              style={{
                border: "none",
                background: "transparent",
                padding: "4px 2px",
                fontSize: 14,
              }}
            />
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
              <div style={{ fontSize: 11.5, color: "var(--text-muted)" }}>
                {activeChat?.adapter} · {activeChat?.model}
                {activeProject ? ` · ${activeProject.name}` : ""}
              </div>
              <button type="submit" className="primary" style={{ padding: "6px 14px" }}>
                <Send size={13} /> Send
              </button>
            </div>
          </form>
        </div>
      </section>

      {/* Optional Right Inspector (Collapsed by default, 100% real data) */}
      {showInspector && (
        <aside
          data-testid="project-inspector"
          style={{
            width: 280,
            minWidth: 280,
            borderLeft: "1px solid var(--border-subtle)",
            background: "var(--bg-surface)",
            padding: 14,
            display: "flex",
            flexDirection: "column",
            gap: 12,
            overflowY: "auto",
          }}
        >
          <div style={{ fontSize: 11.5, fontWeight: 700, color: "var(--text-muted)", textTransform: "uppercase" }}>
            Project Inspector
          </div>
          {!activeProject ? (
            <div className="card" style={{ padding: 12, fontSize: 12.5, color: "var(--text-secondary)" }}>
              No project open. Click <strong>Open Project</strong> to inspect a <code>.harness</code> workspace.
            </div>
          ) : (
            <>
              <div className="card" style={{ padding: 12, fontSize: 12.5 }}>
                <div style={{ fontWeight: 700, marginBottom: 4 }}>{activeProject.name}</div>
                <div className="mono" style={{ fontSize: 11, color: "var(--text-muted)", wordBreak: "break-all" }}>
                  {activeProject.root}
                </div>
                <div style={{ marginTop: 8, display: "flex", flexWrap: "wrap", gap: 4 }}>
                  <span className={`pill ${activeProject.has_harness ? "emerald" : ""}`}>
                    {activeProject.has_harness ? ".harness detected" : "Plain folder"}
                  </span>
                </div>
              </div>

              {verifierGate && verifierGate.active && (
                <div className="card" data-testid="verifier-gate-card" style={{ padding: 12, borderColor: "var(--accent-amber-border)" }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 700, fontSize: 12.5 }}>
                    <Shield size={13} color="var(--accent-amber)" />
                    VERIFY GATE · R{Math.max(1, verifierGate.round)}
                  </div>
                  <div style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 4 }}>
                    Phase: {verifierGate.phase}
                  </div>
                </div>
              )}

              <div className="card" style={{ padding: 12, fontSize: 12.5 }}>
                <div style={{ fontWeight: 600, marginBottom: 4 }}>Active Hooks ({hooks.length})</div>
                {hooks.length === 0 ? (
                  <div style={{ color: "var(--text-muted)", fontSize: 12 }}>No message hooks configured.</div>
                ) : (
                  hooks.map((h) => (
                    <div key={`${h.scope}-${h.name}`} style={{ fontSize: 12, marginTop: 4 }}>
                      <span className="mono">{h.name}</span> [{h.scope}]
                    </div>
                  ))
                )}
              </div>

              <div className="card" style={{ padding: 12, fontSize: 12.5 }}>
                <div style={{ fontWeight: 600, marginBottom: 4 }}>Journal Entries ({journal.length})</div>
                {journal.length === 0 ? (
                  <div style={{ color: "var(--text-muted)", fontSize: 12 }}>No journal entries loaded.</div>
                ) : (
                  journal.slice(0, 5).map((j) => (
                    <div key={j.id} style={{ fontSize: 12, marginTop: 4 }}>
                      <span className="mono">#{j.id}</span> {j.title}
                    </div>
                  ))
                )}
              </div>
            </>
          )}
        </aside>
      )}
    </div>
  );
}
