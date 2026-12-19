import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import {
  AlertCircle,
  Check,
  ChevronDown,
  FolderOpen,
  Loader2,
  MessageSquare,
  PanelRight,
  Plus,
  Send,
  Shield,
  Sparkles,
  Square,
  Trash2,
  Wrench,
  X,
} from "lucide-react";
import {
  ADAPTER_MODELS,
  formatRelativeTime,
  providerToAdapterKind,
  type ActiveMode,
  type AdapterKind,
  type AuthorizedAdapter,
  type ChatSession,
  type JournalItem,
  type MessageHookItem,
  type OpenedProject,
  type VerifierGateStatus,
} from "../lib/ipc";
import { UltimatoolLogo } from "./UltimatoolLogo";
import { MarkdownMessage } from "./MarkdownMessage";

const FALLBACK_ADAPTERS: AdapterKind[] = ["Antigravity", "Claude Code", "Codex", "OpenCode", "Ollama"];

interface Props {
  chats: ChatSession[];
  activeChatId: string;
  projects: OpenedProject[];
  activeProject: OpenedProject | null;
  authorizedAdapters: AuthorizedAdapter[];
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
  onStopChat: (chatId: string) => void;
  onAnswerAsk: (chatId: string, answer: "once" | "always" | "deny") => void;
  onAdapterChange: (chatId: string, adapter: AdapterKind, provider?: string, model?: string) => void;
  onModeChange: (chatId: string, mode: ActiveMode) => void;
}

export function Workspace({
  chats,
  activeChatId,
  projects,
  activeProject,
  authorizedAdapters,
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
  onStopChat,
  onAnswerAsk,
  onAdapterChange,
  onModeChange,
}: Props) {
  const [draft, setDraft] = useState("");
  const [showInspector, setShowInspector] = useState(false);
  const [modelMenuOpen, setModelMenuOpen] = useState(false);
  const scrollEndRef = useRef<HTMLDivElement | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const modelPickerRef = useRef<HTMLDivElement | null>(null);

  const activeChat = chats.find((c) => c.id === activeChatId) ?? chats[0];

  // Close model popover on outside click or Escape.
  useEffect(() => {
    if (!modelMenuOpen) return;
    const onMouseDown = (e: MouseEvent) => {
      if (modelPickerRef.current && !modelPickerRef.current.contains(e.target as Node)) {
        setModelMenuOpen(false);
      }
    };
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape") setModelMenuOpen(false);
    };
    document.addEventListener("mousedown", onMouseDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onMouseDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [modelMenuOpen]);

  // Auto-scroll to bottom when messages or streaming output grow.
  useEffect(() => {
    scrollEndRef.current?.scrollIntoView?.({ behavior: "smooth", block: "end" });
  }, [activeChat?.id, activeChat?.messages.length, activeChat?.streamingText, activeChat?.pendingAsk]);

  // Auto-resize composer textarea cleanly.
  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 180)}px`;
  }, [draft]);

  const submitDraft = () => {
    const trimmed = draft.trim();
    if (!trimmed || !activeChat) return;
    onSendMessage(activeChat.id, trimmed);
    setDraft("");
  };

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    submitDraft();
  };

  const handleComposerKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      submitDraft();
    }
  };

  // Build real adapter/model dropdown options from daemon's authorized_models when available.
  const modelOptions: Array<{ key: string; label: string; adapter: AdapterKind; provider?: string; model: string }> =
    authorizedAdapters.length > 0
      ? authorizedAdapters.flatMap((a) => {
          const kind = providerToAdapterKind(a.adapter);
          const list = a.models.length > 0 ? a.models : [ADAPTER_MODELS[kind]];
          return list.map((m) => ({
            key: `${a.adapter}::${m}`,
            label: `${kind} · ${m}`,
            adapter: kind,
            provider: a.adapter,
            model: m,
          }));
        })
      : FALLBACK_ADAPTERS.map((a) => ({
          key: `${a}::${ADAPTER_MODELS[a]}`,
          label: `${a} · ${ADAPTER_MODELS[a]}`,
          adapter: a,
          provider: undefined,
          model: ADAPTER_MODELS[a],
        }));

  const currentSelectValue = (() => {
    if (!activeChat) return modelOptions[0]?.key ?? "";
    const exact = modelOptions.find(
      (o) =>
        (o.provider && activeChat.provider && o.provider === activeChat.provider && o.model === activeChat.model) ||
        (o.adapter === activeChat.adapter && o.model === activeChat.model)
    );
    if (exact) return exact.key;
    const byAdapter = modelOptions.find((o) => o.adapter === activeChat.adapter);
    return byAdapter?.key ?? modelOptions[0]?.key ?? "";
  })();

  return (
    <div style={{ flex: 1, display: "flex", minHeight: 0, overflow: "hidden" }}>
      {/* Clean Classic LLM Left Sidebar */}
      <aside
        style={{
          width: 268,
          minWidth: 268,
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
            <button onClick={onOpenProject} style={{ padding: "2px 6px", fontSize: 11 }}>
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
            <span>Chats</span>
            <span>{chats.length}</span>
          </div>
          <div style={{ display: "flex", flexDirection: "column", gap: 3, overflowY: "auto" }}>
            {chats.map((chat) => {
              const selected = chat.id === activeChat?.id;
              const rel = formatRelativeTime(chat.lastMs);
              return (
                <div
                  key={chat.id}
                  style={{
                    display: "flex",
                    alignItems: "center",
                    gap: 4,
                    padding: "7px 8px",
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
                      gap: 7,
                    }}
                  >
                    {chat.live ? (
                      <span
                        className={`live-dot ${chat.running ? "running" : ""}`}
                        title={chat.running ? "Agent running" : "Live session"}
                      />
                    ) : (
                      <MessageSquare size={13} style={{ flexShrink: 0, color: "var(--text-muted)" }} />
                    )}
                    <div style={{ flex: 1, minWidth: 0, display: "flex", flexDirection: "column", gap: 1 }}>
                      <span
                        style={{
                          overflow: "hidden",
                          textOverflow: "ellipsis",
                          whiteSpace: "nowrap",
                          fontWeight: selected ? 600 : 450,
                          fontSize: 12.5,
                        }}
                      >
                        {chat.title}
                      </span>
                      {(chat.live || rel) && (
                        <span style={{ fontSize: 10.5, color: "var(--text-muted)", display: "flex", gap: 6 }}>
                          <span>{chat.adapter}</span>
                          {rel && <span>· {rel}</span>}
                        </span>
                      )}
                    </div>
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
          <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
            <span
              style={{
                fontWeight: 600,
                fontSize: 13,
                color: "var(--text-primary)",
                overflow: "hidden",
                textOverflow: "ellipsis",
                whiteSpace: "nowrap",
                maxWidth: 360,
              }}
              title={activeChat?.title}
            >
              {activeChat?.title || "New Chat"}
            </span>
            {activeChat?.live && (
              <span className="pill emerald" style={{ fontSize: 11 }}>
                <span className={`live-dot ${activeChat.running ? "running" : ""}`} />
                {activeChat.syncMode === "live_elsewhere" ? "Live in TUI" : "Live"}
              </span>
            )}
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
          {!activeChat || (activeChat.messages.length === 0 && !activeChat.running && !activeChat.streamingText) ? (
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
            <div className="chat-column" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              {activeChat.messages.map((msg) => {
                if (msg.role === "tool") {
                  return (
                    <div key={msg.id} style={{ display: "flex", justifyContent: "flex-start" }}>
                      <span className="tool-pill mono" title={msg.text}>
                        <Wrench size={11} color="var(--accent-amber)" />
                        <strong>{msg.meta ?? "tool"}</strong>
                        {msg.text && (
                          <span style={{ color: "var(--text-muted)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", maxWidth: 420 }}>
                            {msg.text}
                          </span>
                        )}
                      </span>
                    </div>
                  );
                }

                if (msg.role === "user") {
                  return (
                    <div key={msg.id} style={{ display: "flex", flexDirection: "column", alignItems: "flex-end" }}>
                      <div
                        style={{
                          maxWidth: "82%",
                          padding: "10px 14px",
                          borderRadius: 14,
                          background: "var(--bg-elevated)",
                          border: "1px solid var(--border-strong)",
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
                          <strong>You</strong>
                          {msg.time && <span>{msg.time}</span>}
                        </div>
                        <div>{msg.text}</div>
                      </div>
                    </div>
                  );
                }

                return (
                  <div key={msg.id} style={{ display: "flex", flexDirection: "column", alignItems: "flex-start" }}>
                    <div
                      style={{
                        width: "100%",
                        padding: "14px 18px",
                        borderRadius: 14,
                        background: msg.role === "system" ? "var(--bg-surface)" : "var(--bg-card)",
                        border: `1px solid ${msg.role === "system" ? "var(--border-subtle)" : "var(--border-subtle)"}`,
                      }}
                    >
                      <div
                        style={{
                          fontSize: 11,
                          color: "var(--text-muted)",
                          marginBottom: 8,
                          display: "flex",
                          justifyContent: "space-between",
                          gap: 12,
                        }}
                      >
                        <strong>{msg.role === "system" ? msg.meta ?? "System" : activeChat.nick || activeChat.adapter}</strong>
                        {msg.time && <span>{msg.time}</span>}
                      </div>
                      {msg.role === "assistant" ? (
                        <MarkdownMessage content={msg.text} />
                      ) : (
                        <div className="mono" style={{ fontSize: 12, color: "var(--text-secondary)", whiteSpace: "pre-wrap" }}>
                          {msg.text}
                        </div>
                      )}
                    </div>
                  </div>
                );
              })}

              {/* Live Streaming Bubble */}
              {(activeChat.running || activeChat.streamingText) && (
                <div style={{ display: "flex", flexDirection: "column", alignItems: "flex-start" }} data-testid="streaming-bubble">
                  <div
                    style={{
                      width: "100%",
                      padding: "14px 18px",
                      borderRadius: 14,
                      background: "var(--bg-card)",
                      border: "1px solid var(--accent-amber-border)",
                    }}
                  >
                    <div
                      style={{
                        fontSize: 11,
                        color: "var(--accent-amber)",
                        marginBottom: 8,
                        display: "flex",
                        alignItems: "center",
                        gap: 6,
                      }}
                    >
                      <Loader2 size={12} className="spin" />
                      <strong>{activeChat.nick || activeChat.adapter}</strong>
                      <span>
                        {activeChat.syncMode === "live_elsewhere"
                          ? "· waiting for live agent reply…"
                          : "· streaming…"}
                      </span>
                    </div>
                    {activeChat.toolCalls && activeChat.toolCalls.length > 0 && (
                      <div style={{ display: "flex", flexWrap: "wrap", gap: 6, marginBottom: 8 }}>
                        {activeChat.toolCalls.map((t, i) => (
                          <span key={`${t}-${i}`} className="tool-pill mono">
                            <Wrench size={11} color="var(--accent-amber)" /> {t}
                          </span>
                        ))}
                      </div>
                    )}
                    {activeChat.thinkingText && (
                      <div
                        style={{
                          fontSize: 12,
                          color: "var(--text-muted)",
                          fontStyle: "italic",
                          marginBottom: 8,
                          whiteSpace: "pre-wrap",
                        }}
                      >
                        {activeChat.thinkingText.slice(-300)}
                      </div>
                    )}
                    {activeChat.streamingText ? (
                      <MarkdownMessage content={activeChat.streamingText} />
                    ) : (
                      <span style={{ fontSize: 12.5, color: "var(--text-muted)" }}>Thinking…</span>
                    )}
                  </div>
                </div>
              )}

              {/* Inline Permission / Plan / Protocol Approval Card */}
              {activeChat.pendingAsk && (
                <div className="ask-card" data-testid="pending-ask-card">
                  <div style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 700, fontSize: 13 }}>
                    <Shield size={14} color="var(--accent-amber)" />
                    Approval Required: <span className="mono">{activeChat.pendingAsk.toolName}</span>
                  </div>
                  <div className="mono" style={{ fontSize: 12, color: "var(--text-secondary)", whiteSpace: "pre-wrap" }}>
                    {activeChat.pendingAsk.summary}
                  </div>
                  <div style={{ display: "flex", gap: 8 }}>
                    <button
                      type="button"
                      className="primary"
                      onClick={() => onAnswerAsk(activeChat.id, "once")}
                    >
                      <Check size={13} /> Allow once
                    </button>
                    <button
                      type="button"
                      className="emerald"
                      onClick={() => onAnswerAsk(activeChat.id, "always")}
                    >
                      Always allow
                    </button>
                    <button
                      type="button"
                      className="danger"
                      onClick={() => onAnswerAsk(activeChat.id, "deny")}
                    >
                      Deny
                    </button>
                  </div>
                </div>
              )}

              {/* Error Banner */}
              {activeChat.error && (
                <div
                  role="alert"
                  style={{
                    display: "flex",
                    alignItems: "center",
                    gap: 8,
                    padding: "10px 14px",
                    borderRadius: 10,
                    background: "var(--accent-crimson-soft)",
                    border: "1px solid var(--accent-crimson)",
                    color: "var(--accent-crimson)",
                    fontSize: 12.5,
                  }}
                >
                  <AlertCircle size={15} style={{ flexShrink: 0 }} />
                  <span>{activeChat.error}</span>
                </div>
              )}

              <div ref={scrollEndRef} />
            </div>
          )}
        </div>

        {/* Classic Bottom Composer */}
        <div style={{ padding: "0 20px 18px" }}>
          <form onSubmit={handleSubmit} className="chat-column composer-box">
            <textarea
              ref={textareaRef}
              aria-label="Message composer"
              rows={1}
              className="composer-textarea"
              placeholder={
                activeProject
                  ? `Message ${activeChat?.nick || activeChat?.adapter || "assistant"} in ${activeProject.name}… (Enter to send, Shift+Enter for newline)`
                  : `Message ${activeChat?.adapter ?? "assistant"}…`
              }
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={handleComposerKeyDown}
            />
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
              <div className="model-picker" ref={modelPickerRef}>
                <button
                  type="button"
                  aria-label="Select model"
                  aria-haspopup="listbox"
                  aria-expanded={modelMenuOpen}
                  className="model-picker-trigger"
                  onClick={() => setModelMenuOpen((v) => !v)}
                >
                  <Sparkles size={12} color="var(--accent-amber)" style={{ flexShrink: 0 }} />
                  <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {activeChat?.adapter} · {activeChat?.model}
                  </span>
                  <ChevronDown size={12} style={{ flexShrink: 0, opacity: 0.7 }} />
                </button>
                {modelMenuOpen && (
                  <div className="model-picker-menu" role="listbox" aria-label="Models">
                    {Array.from(
                      modelOptions.reduce((map, opt) => {
                        const list = map.get(opt.adapter) ?? [];
                        list.push(opt);
                        map.set(opt.adapter, list);
                        return map;
                      }, new Map<AdapterKind, typeof modelOptions>())
                    ).map(([adapterGroup, opts]) => (
                      <div key={adapterGroup}>
                        <div className="model-picker-group">{adapterGroup}</div>
                        {opts.map((opt) => {
                          const selected = opt.key === currentSelectValue;
                          return (
                            <button
                              key={opt.key}
                              type="button"
                              role="option"
                              aria-selected={selected}
                              className={`model-picker-option ${selected ? "selected" : ""}`}
                              onClick={() => {
                                if (activeChat) {
                                  onAdapterChange(activeChat.id, opt.adapter, opt.provider, opt.model);
                                }
                                setModelMenuOpen(false);
                              }}
                            >
                              <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                                {opt.model}
                              </span>
                              {selected && <Check size={12} color="var(--accent-amber)" style={{ flexShrink: 0 }} />}
                            </button>
                          );
                        })}
                      </div>
                    ))}
                  </div>
                )}
              </div>
              <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                {activeChat?.running && activeChat.syncMode === "owned" && (
                  <button
                    type="button"
                    className="danger"
                    onClick={() => onStopChat(activeChat.id)}
                    style={{ padding: "6px 12px" }}
                  >
                    <Square size={12} /> Stop
                  </button>
                )}
                <button type="submit" className="primary" style={{ padding: "6px 14px" }} disabled={!draft.trim()}>
                  <Send size={13} /> Send
                </button>
              </div>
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
