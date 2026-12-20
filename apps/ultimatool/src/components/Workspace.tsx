import { useEffect, useMemo, useRef, useState, type ClipboardEvent, type DragEvent, type FormEvent, type KeyboardEvent } from "react";
import {
  AlertCircle,
  Check,
  CheckSquare,
  ChevronDown,
  FileDown,
  FileText,
  FolderOpen,
  Loader2,
  MessageSquare,
  PanelLeft,
  PanelRight,
  Paperclip,
  Pencil,
  Pin,
  PinOff,
  Plus,
  RotateCcw,
  Search,
  Send,
  Shield,
  Sparkles,
  Square,
  Trash2,
  X,
} from "lucide-react";
import {
  ADAPTER_MODELS,
  formatRelativeTime,
  isTauriRuntime,
  pickAttachments,
  providerToAdapterKind,
  saveClipboardImage,
  type AdapterKind,
  type AttachmentItem,
  type AuthorizedAdapter,
  type ChatMessage,
  type ChatSession,
  type JournalItem,
  type MessageHookItem,
  type OpenedProject,
  type VerifierGateStatus,
} from "../lib/ipc";
import {
  downloadMarkdownFile,
  formatMultipleMessagesMd,
  formatSingleMessageMd,
  groupChatsByDate,
} from "../lib/chatUtils";
import { UltimatoolLogo } from "./UltimatoolLogo";
import { MarkdownMessage } from "./MarkdownMessage";
import {
  CallbackCard,
  HookCard,
  MessageActionBar,
  ThinkingBlock,
  ToolCallCard,
} from "./ChatCards";

const FALLBACK_ADAPTERS: AdapterKind[] = ["Antigravity", "Claude Code", "Codex", "OpenCode", "Ollama"];

interface Props {
  dataDir: string;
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
  onRenameChat: (id: string, newTitle: string) => void;
  onTogglePinChat: (id: string) => void;
  onOpenProject: () => void;
  onSelectProject: (root: string | null) => void;
  onCloseProject: (root: string) => void;
  onSendMessage: (chatId: string, text: string, attachments?: AttachmentItem[]) => void;
  onRetryLastMessage: (chatId: string) => void;
  onStopChat: (chatId: string) => void;
  onAnswerAsk: (chatId: string, answer: "once" | "always" | "deny") => void;
  onAdapterChange: (chatId: string, adapter: AdapterKind, provider?: string, model?: string) => void;
  onOpenDashboardTab: (tab: "mindmaps" | "flowcharts") => void;
}

export function Workspace({
  dataDir,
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
  onRenameChat,
  onTogglePinChat,
  onOpenProject,
  onSelectProject,
  onCloseProject,
  onSendMessage,
  onRetryLastMessage,
  onStopChat,
  onAnswerAsk,
  onAdapterChange,
  onOpenDashboardTab,
}: Props) {
  const [draft, setDraft] = useState("");
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [showInspector, setShowInspector] = useState(false);
  const [modelMenuOpen, setModelMenuOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [editingChatId, setEditingChatId] = useState<string | null>(null);
  const [editTitleDraft, setEditTitleDraft] = useState("");
  const [selectedMsgIds, setSelectedMsgIds] = useState<Set<string>>(() => new Set());
  const [pendingAttachments, setPendingAttachments] = useState<AttachmentItem[]>([]);
  const [isDragging, setIsDragging] = useState(false);
  const [lightboxSrc, setLightboxSrc] = useState<string | null>(null);

  const scrollEndRef = useRef<HTMLDivElement | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const modelPickerRef = useRef<HTMLDivElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const activeChat = chats.find((c) => c.id === activeChatId) ?? chats[0];

  // Clear multi-select when switching chats.
  useEffect(() => {
    setSelectedMsgIds(new Set());
  }, [activeChat?.id]);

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
  }, [
    activeChat?.id,
    activeChat?.messages.length,
    activeChat?.streamingText,
    activeChat?.thinkingText,
    activeChat?.pendingAsk,
  ]);

  // Auto-resize composer textarea cleanly.
  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 180)}px`;
  }, [draft]);

  const filteredChats = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return chats;
    return chats.filter(
      (c) =>
        c.title.toLowerCase().includes(q) ||
        (c.nick ?? "").toLowerCase().includes(q) ||
        c.adapter.toLowerCase().includes(q)
    );
  }, [chats, searchQuery]);

  const chatGroups = useMemo(() => groupChatsByDate(filteredChats), [filteredChats]);

  const submitDraft = () => {
    const trimmed = draft.trim();
    if ((!trimmed && pendingAttachments.length === 0) || !activeChat) return;
    onSendMessage(activeChat.id, trimmed, pendingAttachments);
    setDraft("");
    setPendingAttachments([]);
  };

  const ingestBrowserFiles = async (files: FileList | File[]) => {
    const list = Array.from(files);
    for (const file of list) {
      const isImg = file.type.startsWith("image/");
      if (isImg) {
        const dataUrl = await new Promise<string>((resolve) => {
          const reader = new FileReader();
          reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : "");
          reader.onerror = () => resolve("");
          reader.readAsDataURL(file);
        });
        const ext = file.type.split("/")[1] || "png";
        if (dataUrl && dataDir && isTauriRuntime()) {
          const saved = await saveClipboardImage(dataDir, dataUrl, ext);
          if (saved) {
            setPendingAttachments((prev) => [...prev, saved]);
            continue;
          }
        }
        setPendingAttachments((prev) => [
          ...prev,
          {
            path: file.name,
            name: file.name,
            size_bytes: file.size,
            is_image: true,
            mime: file.type,
            previewUrl: dataUrl || undefined,
          },
        ]);
      } else {
        setPendingAttachments((prev) => [
          ...prev,
          {
            path: file.name,
            name: file.name,
            size_bytes: file.size,
            is_image: false,
            mime: file.type || "application/octet-stream",
          },
        ]);
      }
    }
  };

  const handleAttachClick = async () => {
    if (isTauriRuntime()) {
      const picked = await pickAttachments();
      if (picked.length > 0) {
        setPendingAttachments((prev) => [...prev, ...picked]);
      }
      return;
    }
    fileInputRef.current?.click();
  };

  const handlePaste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const items = e.clipboardData?.items;
    if (!items) return;
    const files: File[] = [];
    for (const item of Array.from(items)) {
      if (item.kind === "file") {
        const f = item.getAsFile();
        if (f) files.push(f);
      }
    }
    if (files.length > 0) {
      e.preventDefault();
      void ingestBrowserFiles(files);
    }
  };

  const handleDragOver = (e: DragEvent) => {
    e.preventDefault();
    setIsDragging(true);
  };

  const handleDragLeave = () => {
    setIsDragging(false);
  };

  const handleDrop = (e: DragEvent) => {
    e.preventDefault();
    setIsDragging(false);
    if (e.dataTransfer?.files && e.dataTransfer.files.length > 0) {
      void ingestBrowserFiles(e.dataTransfer.files);
    }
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

  const toggleSelectMsg = (id: string) => {
    setSelectedMsgIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const handleExportSingle = (msg: ChatMessage) => {
    if (!activeChat) return;
    const author = msg.role === "user" ? "You" : activeChat.nick || activeChat.adapter;
    downloadMarkdownFile(`${activeChat.title}-${msg.id}.md`, formatSingleMessageMd(msg, author));
  };

  const handleExportSelected = () => {
    if (!activeChat || selectedMsgIds.size === 0) return;
    const chosen = activeChat.messages.filter((m) => selectedMsgIds.has(m.id));
    if (chosen.length === 0) return;
    downloadMarkdownFile(
      `${activeChat.title}-selection.md`,
      formatMultipleMessagesMd(activeChat.title, chosen, activeChat.nick || activeChat.adapter)
    );
    setSelectedMsgIds(new Set());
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

  const liveActivityLabel = (() => {
    if (!activeChat?.running) return null;
    if (activeChat.activeTool) return `Running tool: ${activeChat.activeTool}…`;
    if (activeChat.activityPhase === "typing" || activeChat.streamingText) return "Typing…";
    if (activeChat.activityPhase === "thinking" || activeChat.thinkingText) return "Thinking…";
    return activeChat.syncMode === "live_elsewhere" ? "Waiting for live agent…" : "Thinking…";
  })();

  return (
    <div style={{ flex: 1, display: "flex", minHeight: 0, overflow: "hidden" }}>
      {/* Commercial Date-Grouped Left Sidebar (ported from llm-dashboard) */}
      {sidebarOpen && (
        <aside
          style={{
            width: 256,
            minWidth: 256,
            borderRight: "1px solid var(--border-subtle)",
            background: "var(--bg-surface)",
            display: "flex",
            flexDirection: "column",
            padding: 10,
            gap: 10,
            overflowY: "auto",
          }}
        >
          <button
            className="primary"
            style={{ width: "100%", justifyContent: "center" }}
            onClick={onNewChat}
          >
            <Plus size={14} /> New Chat
          </button>

          {/* Search chats */}
          <div style={{ position: "relative" }}>
            <Search
              size={13}
              style={{
                position: "absolute",
                left: 9,
                top: "50%",
                transform: "translateY(-50%)",
                color: "var(--text-muted)",
                pointerEvents: "none",
              }}
            />
            <input
              type="text"
              aria-label="Search chats"
              placeholder="Search chats…"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              style={{ width: "100%", padding: "6px 26px 6px 28px", fontSize: 12.5 }}
            />
            {searchQuery && (
              <button
                type="button"
                aria-label="Clear search"
                onClick={() => setSearchQuery("")}
                style={{
                  position: "absolute",
                  right: 5,
                  top: "50%",
                  transform: "translateY(-50%)",
                  border: "none",
                  background: "transparent",
                  padding: 2,
                  color: "var(--text-muted)",
                }}
              >
                <X size={12} />
              </button>
            )}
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
                aria-label="Open Project"
                title="Open a local project folder (.harness or any directory)"
                style={{ padding: "2px 7px", fontSize: 11 }}
              >
                <FolderOpen size={11} /> Open…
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

          {/* Date-Grouped Chats List */}
          <div style={{ flex: 1, minHeight: 0, display: "flex", flexDirection: "column", gap: 10, overflowY: "auto" }}>
            {chatGroups.length === 0 ? (
              <div style={{ fontSize: 12, color: "var(--text-muted)", textAlign: "center", padding: "16px 8px" }}>
                No matching chats
              </div>
            ) : (
              chatGroups.map((group) => (
                <div key={group.label}>
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      fontSize: 10.5,
                      fontWeight: 700,
                      letterSpacing: "0.06em",
                      color: "var(--text-muted)",
                      textTransform: "uppercase",
                      marginBottom: 4,
                      padding: "0 4px",
                    }}
                  >
                    <span>{group.label}</span>
                    <span>{group.items.length}</span>
                  </div>
                  <div style={{ display: "flex", flexDirection: "column", gap: 3 }}>
                    {group.items.map((chat) => {
                      const selected = chat.id === activeChat?.id;
                      const isEditing = editingChatId === chat.id;
                      const rel = formatRelativeTime(chat.lastMs);
                      return (
                        <div
                          key={chat.id}
                          style={{
                            display: "flex",
                            alignItems: "center",
                            gap: 3,
                            padding: "6px 7px",
                            borderRadius: 8,
                            border: `1px solid ${selected ? "var(--border-strong)" : "transparent"}`,
                            background: selected ? "var(--bg-elevated)" : "transparent",
                          }}
                        >
                          {isEditing ? (
                            <input
                              aria-label="Rename chat input"
                              value={editTitleDraft}
                              onChange={(e) => setEditTitleDraft(e.target.value)}
                              onBlur={() => {
                                onRenameChat(chat.id, editTitleDraft);
                                setEditingChatId(null);
                              }}
                              onKeyDown={(e) => {
                                if (e.key === "Enter") {
                                  onRenameChat(chat.id, editTitleDraft);
                                  setEditingChatId(null);
                                } else if (e.key === "Escape") {
                                  setEditingChatId(null);
                                }
                              }}
                              autoFocus
                              style={{ flex: 1, padding: "2px 6px", fontSize: 12 }}
                            />
                          ) : (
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
                          )}
                          {!isEditing && (
                            <div style={{ display: "inline-flex", alignItems: "center", gap: 1 }}>
                              <button
                                type="button"
                                aria-label={chat.pinned ? `Unpin chat ${chat.title}` : `Pin chat ${chat.title}`}
                                title={chat.pinned ? "Unpin" : "Pin"}
                                onClick={() => onTogglePinChat(chat.id)}
                                style={{ border: "none", background: "transparent", padding: 2, color: chat.pinned ? "var(--accent-amber)" : "var(--text-muted)" }}
                              >
                                {chat.pinned ? <PinOff size={11} /> : <Pin size={11} />}
                              </button>
                              <button
                                type="button"
                                aria-label={`Rename chat ${chat.title}`}
                                title="Rename"
                                onClick={() => {
                                  setEditingChatId(chat.id);
                                  setEditTitleDraft(chat.title);
                                }}
                                style={{ border: "none", background: "transparent", padding: 2, color: "var(--text-muted)" }}
                              >
                                <Pencil size={11} />
                              </button>
                              {chats.length > 1 && (
                                <button
                                  type="button"
                                  aria-label={`Delete chat ${chat.title}`}
                                  title="Delete"
                                  onClick={() => onDeleteChat(chat.id)}
                                  style={{ border: "none", background: "transparent", padding: 2, color: "var(--text-muted)" }}
                                >
                                  <Trash2 size={11} />
                                </button>
                              )}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                </div>
              ))
            )}
          </div>
        </aside>
      )}

      {/* Main Commercial Chat Column */}
      <section style={{ flex: 1, display: "flex", flexDirection: "column", minWidth: 0, minHeight: 0 }}>
        {/* Minimal Top Header */}
        <div
          style={{
            height: 46,
            padding: "0 16px",
            borderBottom: "1px solid var(--border-subtle)",
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 10,
            background: "var(--bg-app)",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
            <button
              type="button"
              aria-label="Toggle chats sidebar"
              onClick={() => setSidebarOpen((v) => !v)}
              title="Toggle sidebar"
              style={{ padding: "5px 7px" }}
            >
              <PanelLeft size={14} />
            </button>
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
                {activeChat.syncMode === "shared"
                  ? "Live · Shared"
                  : activeChat.syncMode === "live_elsewhere"
                    ? "Live in TUI"
                    : "Live"}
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
            {activeChat && activeChat.mode !== "chat" && (
              <span
                className="pill"
                style={{
                  fontSize: 11,
                  borderColor: "var(--accent-amber-border)",
                  color: "var(--accent-amber)",
                  background: "var(--accent-amber-soft)",
                }}
                title="Current harness mode (controlled by the agent)"
              >
                {activeChat.mode === "plan" ? "Planning Pipeline" : "Debug Pipeline"}
              </span>
            )}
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

        {/* Messages or Classic Empty State over Signature Engineering Dot Grid */}
        <div
          className="dot-canvas"
          style={{ flex: 1, overflowY: "auto", padding: "24px 20px", display: "flex", flexDirection: "column" }}
        >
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
            <div className="chat-column" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
              {activeChat.messages.map((msg) => {
                if (msg.role === "tool") {
                  return (
                    <ToolCallCard
                      key={msg.id}
                      msg={msg}
                      ctx={activeProject && dataDir ? { data_dir: dataDir, root: activeProject.root } : null}
                      onOpenDashboardTab={onOpenDashboardTab}
                    />
                  );
                }

                if (msg.role === "hook") {
                  return <HookCard key={msg.id} msg={msg} />;
                }

                if (msg.role === "callback") {
                  return <CallbackCard key={msg.id} msg={msg} />;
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
                          border: `1px solid ${selectedMsgIds.has(msg.id) ? "var(--accent-emerald)" : "var(--border-strong)"}`,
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
                        {msg.attachments && msg.attachments.length > 0 && (
                          <div className="attachment-strip" style={{ marginBottom: 6 }}>
                            {msg.attachments.map((att, idx) => (
                              <div key={`${att.path}-${idx}`} className="attachment-chip">
                                {att.is_image && att.previewUrl ? (
                                  <img
                                    src={att.previewUrl}
                                    alt={att.name}
                                    className="attachment-thumb"
                                    onClick={() => setLightboxSrc(att.previewUrl!)}
                                  />
                                ) : (
                                  <FileText size={14} color="var(--accent-cyan)" style={{ flexShrink: 0 }} />
                                )}
                                <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                                  {att.name}
                                </span>
                              </div>
                            ))}
                          </div>
                        )}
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
                        border: `1px solid ${selectedMsgIds.has(msg.id) ? "var(--accent-emerald)" : "var(--border-subtle)"}`,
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
                      {msg.thinking && <ThinkingBlock thinking={msg.thinking} />}
                      {msg.role === "assistant" ? (
                        <>
                          {msg.text && <MarkdownMessage content={msg.text} />}
                          <MessageActionBar
                            text={msg.text}
                            selected={selectedMsgIds.has(msg.id)}
                            onToggleSelect={() => toggleSelectMsg(msg.id)}
                            onExportMd={() => handleExportSingle(msg)}
                          />
                        </>
                      ) : (
                        <div className="mono" style={{ fontSize: 12, color: "var(--text-secondary)", whiteSpace: "pre-wrap" }}>
                          {msg.text}
                        </div>
                      )}
                    </div>
                  </div>
                );
              })}

              {/* Live Activity & Streaming Bubble (works for BOTH owned & live_elsewhere TUI sessions) */}
              {(activeChat.running || activeChat.streamingText || activeChat.thinkingText) && (
                <div style={{ display: "flex", flexDirection: "column", gap: 8 }} data-testid="streaming-bubble">
                  <div className="activity-bar" data-testid="live-activity-bar">
                    <Loader2 size={14} color="var(--accent-amber)" className="spin" style={{ flexShrink: 0 }} />
                    <strong>{activeChat.nick || activeChat.adapter}</strong>
                    <span style={{ color: "var(--accent-amber)", fontWeight: 500 }}>{liveActivityLabel}</span>
                  </div>
                  {activeChat.thinkingText && <ThinkingBlock thinking={activeChat.thinkingText} live />}
                  {activeChat.streamingText && (
                    <div
                      style={{
                        width: "100%",
                        padding: "14px 18px",
                        borderRadius: 14,
                        background: "var(--bg-card)",
                        border: "1px solid var(--accent-amber-border)",
                      }}
                    >
                      <MarkdownMessage content={activeChat.streamingText} />
                    </div>
                  )}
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

              {/* Error Banner with Retry button (ported from llm-dashboard) */}
              {activeChat.error && (
                <div
                  role="alert"
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 10,
                    padding: "10px 14px",
                    borderRadius: 10,
                    background: "var(--accent-crimson-soft)",
                    border: "1px solid var(--accent-crimson)",
                    color: "var(--accent-crimson)",
                    fontSize: 12.5,
                  }}
                >
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <AlertCircle size={15} style={{ flexShrink: 0 }} />
                    <span>{activeChat.error}</span>
                  </div>
                  {!activeChat.running && activeChat.messages.some((m) => m.role === "user") && (
                    <button
                      type="button"
                      className="danger"
                      onClick={() => onRetryLastMessage(activeChat.id)}
                      style={{ padding: "4px 10px", fontSize: 11.5 }}
                    >
                      <RotateCcw size={12} /> Retry
                    </button>
                  )}
                </div>
              )}

              <div ref={scrollEndRef} />
            </div>
          )}
        </div>

        {/* Sticky Multi-Select Export Bar + Bottom Composer */}
        <div style={{ padding: "0 20px 18px" }}>
          {selectedMsgIds.size > 0 && (
            <div className="chat-column select-bar" data-testid="multi-select-bar">
              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <CheckSquare size={14} color="var(--accent-emerald)" />
                <span>
                  Selected: <strong>{selectedMsgIds.size}</strong>
                </span>
              </div>
              <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                <button type="button" className="emerald" onClick={handleExportSelected}>
                  <FileDown size={13} /> Export .md ({selectedMsgIds.size})
                </button>
                <button
                  type="button"
                  aria-label="Clear selection"
                  onClick={() => setSelectedMsgIds(new Set())}
                  style={{ padding: "4px 7px" }}
                >
                  <X size={13} />
                </button>
              </div>
            </div>
          )}

          <form
            onSubmit={handleSubmit}
            onDragOver={handleDragOver}
            onDragLeave={handleDragLeave}
            onDrop={handleDrop}
            className={`chat-column composer-box ${isDragging ? "drag-active" : ""}`}
          >
            <input
              ref={fileInputRef}
              type="file"
              multiple
              style={{ display: "none" }}
              onChange={(e) => {
                if (e.target.files) {
                  void ingestBrowserFiles(e.target.files);
                  e.target.value = "";
                }
              }}
            />

            {pendingAttachments.length > 0 && (
              <div className="attachment-strip" data-testid="pending-attachments">
                {pendingAttachments.map((att, idx) => (
                  <div key={`${att.path}-${idx}`} className="attachment-chip">
                    {att.is_image && att.previewUrl ? (
                      <img
                        src={att.previewUrl}
                        alt={att.name}
                        className="attachment-thumb"
                        onClick={() => setLightboxSrc(att.previewUrl!)}
                      />
                    ) : (
                      <FileText size={14} color="var(--accent-cyan)" style={{ flexShrink: 0 }} />
                    )}
                    <div style={{ minWidth: 0, overflow: "hidden" }}>
                      <div style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", fontWeight: 500 }}>
                        {att.name}
                      </div>
                      {att.size_bytes != null && att.size_bytes > 0 && (
                        <div style={{ fontSize: 10, color: "var(--text-muted)" }}>
                          {(att.size_bytes / 1024).toFixed(1)} KB
                        </div>
                      )}
                    </div>
                    <button
                      type="button"
                      aria-label={`Remove attachment ${att.name}`}
                      onClick={() => setPendingAttachments((prev) => prev.filter((_, i) => i !== idx))}
                      style={{ border: "none", background: "transparent", padding: 2, color: "var(--text-muted)" }}
                    >
                      <X size={12} />
                    </button>
                  </div>
                ))}
              </div>
            )}

            <textarea
              ref={textareaRef}
              aria-label="Message composer"
              rows={1}
              className="composer-textarea"
              placeholder={
                activeProject
                  ? `Message ${activeChat?.nick || activeChat?.adapter || "assistant"} in ${activeProject.name}… (Ctrl+V to paste image, drag files here)`
                  : `Message ${activeChat?.adapter ?? "assistant"}…`
              }
              value={draft}
              onPaste={handlePaste}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={handleComposerKeyDown}
            />
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
              <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                <button
                  type="button"
                  aria-label="Attach files or images"
                  title="Attach images or files (or Ctrl+V / drag & drop)"
                  onClick={() => void handleAttachClick()}
                  style={{ padding: "4px 8px", border: "1px solid transparent", background: "transparent", color: "var(--text-secondary)" }}
                >
                  <Paperclip size={14} />
                </button>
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
                {activeChat?.lastUsage && (activeChat.lastUsage.input || activeChat.lastUsage.output) ? (
                  <span className="mono" style={{ fontSize: 10.5, color: "var(--text-muted)" }}>
                    {((activeChat.lastUsage.input ?? 0) + (activeChat.lastUsage.output ?? 0)).toLocaleString()} tok
                  </span>
                ) : null}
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
                <button
                  type="submit"
                  className="primary"
                  style={{ padding: "6px 14px" }}
                  disabled={!draft.trim() && pendingAttachments.length === 0}
                >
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

      {/* Full-screen Image Lightbox */}
      {lightboxSrc && (
        <div
          className="lightbox-backdrop"
          role="dialog"
          aria-label="Image preview"
          onClick={() => setLightboxSrc(null)}
        >
          <img src={lightboxSrc} alt="Full preview" className="lightbox-img" onClick={(e) => e.stopPropagation()} />
        </div>
      )}
    </div>
  );
}
