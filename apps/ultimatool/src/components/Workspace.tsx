import { useCallback, useEffect, useMemo, useRef, useState, type DragEvent, type ReactNode } from "react";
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
  Shield,
  Trash2,
  X,
} from "lucide-react";
import {
  fetchProjectActivePlan,
  formatRelativeTime,
  inspectAttachments,
  isTauriRuntime,
  pickAttachments,
  saveClipboardImage,
  subscribeNativeDragDrop,
  type ActivePlanData,
  type AdapterKind,
  type AttachmentItem,
  type AuthorizedAdapter,
  type ChatMessage,
  type ChatSession,
  type JournalItem,
  type MessageHookItem,
  type OpenedProject,
  type OrchestraSubagent,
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
import { ProjectInspector } from "./ProjectInspector";
import { PinnedPlanBar } from "./PinnedPlanBar";
import { ChatComposer } from "./ChatComposer";
import { MessageEditorModal } from "./MessageEditorModal";

interface Props {
  dataDir: string;
  chats: ChatSession[];
  openTabIds: string[];
  activeChatId: string;
  projects: OpenedProject[];
  activeProject: OpenedProject | null;
  authorizedAdapters: AuthorizedAdapter[];
  hooks: MessageHookItem[];
  journal: JournalItem[];
  verifierGate?: VerifierGateStatus;
  monitors?: Array<{ id?: string; name?: string; description?: string; status?: string }>;
  onSelectChat: (id: string) => void;
  onCloseTab: (id: string) => void;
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
  onOpenDashboardTab: (tab: "mindmaps" | "flowcharts" | "prompts") => void;
  onTogglePlanMode?: (chatId: string) => void;
  onStopMonitor?: (id: string) => void;
  onUnqueueLast?: (chatId: string) => string | null;
  zenMode?: boolean;
  onToggleZenMode?: () => void;
  onUpdateMessage?: (chatId: string, msgId: string, newText: string) => void;
  onDeleteMessage?: (chatId: string, msgId: string) => void;
  onOpenChatEdit?: (chatId: string) => void;
  onDumpZip?: (chatId: string) => void;
  onOpenRooms?: () => void;
  onTranscribeVoice?: (audioBase64: string, mimeType: string) => Promise<string | null>;
  subagents?: OrchestraSubagent[];
  onAnswerSubagentPermission?: (nick: string, answer: "once" | "always" | "deny") => void;
  orchestrating?: boolean;
  onToggleOrchestrate?: () => void;
  onOpenSpawnSlave?: () => void;
  onFocusSlaveWindow?: (sa: OrchestraSubagent) => void;
  onOpenSlaveLog?: (nick: string) => void;
  onCloseSlave?: (nick: string) => void;
}

export function Workspace({
  dataDir,
  chats,
  openTabIds,
  activeChatId,
  projects,
  activeProject,
  authorizedAdapters,
  hooks,
  journal,
  verifierGate,
  monitors = [],
  onSelectChat,
  onCloseTab,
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
  onTogglePlanMode: _onTogglePlanMode,
  onStopMonitor,
  onUnqueueLast,
  zenMode = false,
  onToggleZenMode,
  onUpdateMessage,
  onDeleteMessage,
  onOpenChatEdit: _onOpenChatEdit,
  onDumpZip: _onDumpZip,
  onOpenRooms: _onOpenRooms,
  onTranscribeVoice,
  subagents = [],
  onAnswerSubagentPermission,
  orchestrating = false,
  onToggleOrchestrate: _onToggleOrchestrate,
  onOpenSpawnSlave,
  onFocusSlaveWindow,
  onOpenSlaveLog,
  onCloseSlave,
}: Props) {
  const [sidebarOpen, setSidebarOpen] = useState(() => !activeChatId.startsWith("session:"));
  const prevActiveChatIdRef = useRef<string>(activeChatId);
  useEffect(() => {
    if (activeChatId !== prevActiveChatIdRef.current) {
      prevActiveChatIdRef.current = activeChatId;
      if (activeChatId.startsWith("session:")) {
        setSidebarOpen(false);
      }
    }
  }, [activeChatId]);
  const [showInspector, setShowInspector] = useState(false);
  const [rawMode, setRawMode] = useState(false);
  const [editMode, setEditMode] = useState(false);
  const [editingMsg, setEditingMsg] = useState<ChatMessage | null>(null);
  const [searchQuery, setSearchQuery] = useState("");
  useEffect(() => {
    setEditMode(false);
    setEditingMsg(null);
  }, [activeChatId]);

  const [editingChatId, setEditingChatId] = useState<string | null>(null);
  const [editTitleDraft, setEditTitleDraft] = useState("");
  const [selectedMsgIds, setSelectedMsgIds] = useState<Set<string>>(() => new Set());
  const [attachmentsByChat, setAttachmentsByChat] = useState<Record<string, AttachmentItem[]>>({});
  const [isDragging, setIsDragging] = useState(false);
  const [lightboxSrc, setLightboxSrc] = useState<string | null>(null);
  const [showScrollDown, setShowScrollDown] = useState(false);
  const [activePlan, setActivePlan] = useState<ActivePlanData | null>(null);
  const [monitorsOpen, setMonitorsOpen] = useState(false);

  const messagesScrollRef = useRef<HTMLDivElement | null>(null);
  const messagesContentRef = useRef<HTMLDivElement | null>(null);
  const isNearBottomRef = useRef<boolean>(true);
  const scrollEndRef = useRef<HTMLDivElement | null>(null);
  const dragCounterRef = useRef<number>(0);

  const activeChat = chats.find((c) => c.id === activeChatId) ?? chats[0];
  const draftKey = activeChat?.id ?? "__default__";
  const draftKeyRef = useRef<string>(draftKey);
  draftKeyRef.current = draftKey;

  const pendingAttachments = attachmentsByChat[draftKey] ?? [];

  const setPendingAttachments = useCallback(
    (updater: AttachmentItem[] | ((prev: AttachmentItem[]) => AttachmentItem[])) => {
      const key = draftKeyRef.current;
      setAttachmentsByChat((prev) => {
        const current = prev[key] ?? [];
        const next = typeof updater === "function" ? updater(current) : updater;
        if (next.length === 0) {
          const copy = { ...prev };
          delete copy[key];
          return copy;
        }
        return { ...prev, [key]: next };
      });
    },
    []
  );

  // Live active Debug Pipeline plan flowchart pinned at the top of the chat (journal#2938).
  // Persists completed plans until replaced by a newer plan OR manually dismissed with ×.
  const [dismissedPlanId, setDismissedPlanId] = useState<number | null>(null);
  useEffect(() => {
    if (!activeProject || !dataDir) {
      setActivePlan(null);
      return;
    }
    const storageKey = `ultimatool_last_plan:${activeProject.root}`;
    const dismissKey = `ultimatool_dismissed_plan:${activeProject.root}`;
    try {
      const savedDismiss = localStorage.getItem(dismissKey);
      setDismissedPlanId(savedDismiss ? Number(savedDismiss) : null);
      const cached = localStorage.getItem(storageKey);
      if (cached) {
        const parsed = JSON.parse(cached) as ActivePlanData;
        if (parsed && parsed.map_id) setActivePlan(parsed);
      }
    } catch {
      // ignore storage errors
    }

    let alive = true;
    const ctx = { data_dir: dataDir, root: activeProject.root };
    const fetchPlan = () => {
      void fetchProjectActivePlan(ctx, activeChat?.sessionId).then((res) => {
        if (!alive) return;
        if (res && res.active && res.map_id) {
          setActivePlan(res);
          try {
            localStorage.setItem(storageKey, JSON.stringify(res));
          } catch {
            // ignore
          }
          // If a brand new plan starts, un-dismiss automatically
          setDismissedPlanId((prev) => {
            if (prev != null && prev !== res.map_id) {
              try {
                localStorage.removeItem(dismissKey);
              } catch {
                // ignore
              }
              return null;
            }
            return prev;
          });
        } else {
          // Do not auto-close a previously pinned plan: mark it Completed so it stays visible until
          // a new plan replaces it or the user clicks ×.
          setActivePlan((prev) => {
            if (!prev || !prev.map_id) return null;
            const completed: ActivePlanData = {
              ...prev,
              active: true,
              state: "done",
              active_node_id: null,
              nodes: prev.nodes.map((n) => ({ ...n, active: false, state: "done" })),
            };
            try {
              localStorage.setItem(storageKey, JSON.stringify(completed));
            } catch {
              // ignore
            }
            return completed;
          });
        }
      });
    };
    fetchPlan();
    const timer = activeChat?.running ? setInterval(fetchPlan, 4000) : null;
    return () => {
      alive = false;
      if (timer) clearInterval(timer);
    };
  }, [activeProject?.root, dataDir, activeChat?.sessionId, activeChat?.messages.length, activeChat?.running]);

  const handleDismissPinnedPlan = () => {
    if (!activePlan?.map_id) return;
    setDismissedPlanId(activePlan.map_id);
    if (activeProject) {
      try {
        localStorage.setItem(`ultimatool_dismissed_plan:${activeProject.root}`, String(activePlan.map_id));
      } catch {
        // ignore
      }
    }
  };

  // Clear multi-select when switching chats.
  useEffect(() => {
    setSelectedMsgIds(new Set());
  }, [activeChat?.id]);

  const scrollToBottom = (instant = true) => {
    const el = messagesScrollRef.current;
    if (el) {
      el.scrollTop = el.scrollHeight;
    }
    if (!instant) {
      scrollEndRef.current?.scrollIntoView?.({ behavior: "smooth", block: "end" });
    }
    isNearBottomRef.current = true;
    setShowScrollDown(false);
  };

  const handleMessagesScroll = () => {
    const el = messagesScrollRef.current;
    if (!el) return;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    const near = distanceFromBottom <= 80;
    isNearBottomRef.current = near;
    setShowScrollDown(!near);
  };

  // Always snap to bottom when switching to a different chat.
  useEffect(() => {
    isNearBottomRef.current = true;
    setShowScrollDown(false);
    scrollToBottom(true);
  }, [activeChat?.id]);

  // Follow new messages / streaming output ONLY when pinned near bottom (never yank when scrolled up).
  useEffect(() => {
    if (!isNearBottomRef.current) return;
    scrollToBottom(true);
  }, [
    activeChat?.messages.length,
    activeChat?.streamingText,
    activeChat?.thinkingText,
    activeChat?.pendingAsk,
  ]);

  // Guaranteed bottom-follow when async content (InlineMapCard SVGs, images) expands the list height
  // while the user is pinned at the bottom — and zero interference when scrolled up!
  useEffect(() => {
    const content = messagesContentRef.current;
    if (!content || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (isNearBottomRef.current) {
        const el = messagesScrollRef.current;
        if (el) el.scrollTop = el.scrollHeight;
      }
    });
    observer.observe(content);
    return () => observer.disconnect();
  }, [activeChat?.id, activeChat?.messages.length]);

  const filteredChats = useMemo(() => {
    // Show chats belonging to the currently browsed project in the sidebar (or unattached chats when no project is selected).
    const projectScoped = activeProject
      ? chats.filter((c) => c.projectRoot === activeProject.root)
      : chats;
    const q = searchQuery.trim().toLowerCase();
    if (!q) return projectScoped;
    return projectScoped.filter(
      (c) =>
        c.title.toLowerCase().includes(q) ||
        (c.nick ?? "").toLowerCase().includes(q) ||
        c.adapter.toLowerCase().includes(q)
    );
  }, [chats, activeProject, searchQuery]);

  // Aggregate open chat tabs by project root for the top multi-project tab strip.
  const openTabGroups = useMemo(() => {
    const byId = new Map(chats.map((c) => [c.id, c]));
    const projNameByRoot = new Map(projects.map((p) => [p.root, p.name]));
    const resolvedTabs = openTabIds
      .map((id) => byId.get(id))
      .filter((c): c is ChatSession => Boolean(c));
    if (resolvedTabs.length === 0 && activeChat) {
      resolvedTabs.push(activeChat);
    }
    const groups: Array<{
      key: string;
      projectRoot: string | null;
      projectName: string;
      tabs: ChatSession[];
    }> = [];
    const groupIdx = new Map<string, number>();
    for (const tab of resolvedTabs) {
      const root = tab.projectRoot ?? null;
      const key = root ?? "__local__";
      const existing = groupIdx.get(key);
      if (existing !== undefined) {
        groups[existing].tabs.push(tab);
      } else {
        const name = root
          ? projNameByRoot.get(root) || root.split(/[/\\]/).filter(Boolean).pop() || root
          : "Local";
        groupIdx.set(key, groups.length);
        groups.push({ key, projectRoot: root, projectName: name, tabs: [tab] });
      }
    }
    return { groups, totalTabs: resolvedTabs.length };
  }, [chats, openTabIds, projects, activeChat]);

  const handleSelectChatFromSidebar = (chatId: string) => {
    onSelectChat(chatId);
    setSidebarOpen(false);
  };

  const handleNewChatFromSidebar = () => {
    onNewChat();
    setSidebarOpen(false);
  };

  const chatGroups = useMemo(() => groupChatsByDate(filteredChats), [filteredChats]);

  // Deduplicate inline mindmap/flowchart cards: render strictly ONE InlineMapCard per mapId
  // (on its first message in the chat) and refresh it in place as `revision` increments.
  const inlineMapMeta = useMemo(() => {
    const map = new Map<number, { firstMsgId: string; revision: number }>();
    for (const msg of activeChat?.messages ?? []) {
      if (msg.role === "tool" && msg.mapId && msg.mapTab) {
        const existing = map.get(msg.mapId);
        if (existing) {
          existing.revision += 1;
        } else {
          map.set(msg.mapId, { firstMsgId: msg.id, revision: 1 });
        }
      }
    }
    return map;
  }, [activeChat?.messages]);

  const handleSubmitMessage = useCallback(
    (trimmed: string) => {
      if (!activeChat) return;
      const currentAtts = attachmentsByChat[activeChat.id] ?? [];
      if (!trimmed && currentAtts.length === 0) return;
      onSendMessage(activeChat.id, trimmed, currentAtts);
      setPendingAttachments([]);
      isNearBottomRef.current = true;
      setShowScrollDown(false);
    },
    [activeChat, attachmentsByChat, onSendMessage, setPendingAttachments]
  );

  const ingestBrowserFiles = useCallback(
    async (files: FileList | File[]) => {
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
    },
    [dataDir, setPendingAttachments]
  );

  const handleAttachClick = useCallback(async () => {
    if (isTauriRuntime()) {
      const picked = await pickAttachments();
      if (picked.length > 0) {
        setPendingAttachments((prev) => [...prev, ...picked]);
      }
    }
  }, [setPendingAttachments]);

  const handleRemoveAttachment = useCallback(
    (idx: number) => {
      setPendingAttachments((prev) => prev.filter((_, i) => i !== idx));
    },
    [setPendingAttachments]
  );

  // Native Tauri v2 OS file drag-and-drop across the entire chat window (Telegram-style).
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let alive = true;
    let unlisten: (() => void) | null = null;
    void subscribeNativeDragDrop({
      onEnter: () => {
        if (alive) setIsDragging(true);
      },
      onLeave: () => {
        if (alive) setIsDragging(false);
      },
      onDrop: (paths) => {
        if (!alive || paths.length === 0) return;
        void inspectAttachments(paths).then((items) => {
          if (alive && items.length > 0) {
            setPendingAttachments((prev) => [...prev, ...items]);
          }
        });
      },
    }).then((fn) => {
      if (alive) unlisten = fn;
      else fn();
    });
    return () => {
      alive = false;
      unlisten?.();
    };
  }, []);

  const handleDragEnter = (e: DragEvent) => {
    e.preventDefault();
    dragCounterRef.current += 1;
    setIsDragging(true);
  };

  const handleDragOver = (e: DragEvent) => {
    e.preventDefault();
    if (e.dataTransfer) {
      e.dataTransfer.dropEffect = "copy";
    }
    if (!isDragging) setIsDragging(true);
  };

  const handleDragLeave = (e: DragEvent) => {
    e.preventDefault();
    dragCounterRef.current = Math.max(0, dragCounterRef.current - 1);
    if (dragCounterRef.current === 0) {
      setIsDragging(false);
    }
  };

  const handleDrop = (e: DragEvent) => {
    e.preventDefault();
    dragCounterRef.current = 0;
    setIsDragging(false);
    if (e.dataTransfer?.files && e.dataTransfer.files.length > 0) {
      void ingestBrowserFiles(e.dataTransfer.files);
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

  const liveActivityLabel = (() => {
    if (!activeChat?.running) return null;
    if (activeChat.activeTool) return `Running tool: ${activeChat.activeTool}…`;
    if (activeChat.activityPhase === "typing" || activeChat.streamingText) return "Typing…";
    if (activeChat.activityPhase === "thinking" || activeChat.thinkingText) return "Thinking…";
    return activeChat.syncMode === "live_elsewhere" ? "Waiting for live agent…" : "Thinking…";
  })();

  return (
    <div style={{ flex: 1, display: "flex", minHeight: 0, overflow: "hidden" }}>
      {/* Commercial Date-Grouped Left Sidebar (hidden in Zen Mode) */}
      {sidebarOpen && !zenMode && (
        <aside
          data-testid="chats-sidebar"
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
            onClick={handleNewChatFromSidebar}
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
                              onClick={() => handleSelectChatFromSidebar(chat.id)}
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

      {/* Main Commercial Chat Column — Telegram-style full-chat drag & drop target */}
      <section
        data-testid="chat-workspace-pane"
        onDragEnter={handleDragEnter}
        onDragOver={handleDragOver}
        onDragLeave={handleDragLeave}
        onDrop={handleDrop}
        style={{
          flex: 1,
          display: "flex",
          flexDirection: "column",
          minWidth: 0,
          minHeight: 0,
          position: "relative",
        }}
      >
        {isDragging && (
          <div className="chat-drop-overlay" data-testid="chat-drop-overlay">
            <div className="chat-drop-card">
              <Paperclip size={28} color="var(--accent-indigo-bright)" />
              <div style={{ fontSize: 16, fontWeight: 700, color: "var(--text-primary)" }}>
                Drop files or images anywhere to attach
              </div>
              <div style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
                Images will preview inline; files attach directly to your next message
              </div>
            </div>
          </div>
        )}
        {/* Top Header with Sidebar Toggle + Project-Aggregated Multi-Tab Strip (hidden in Zen Mode) */}
        {!zenMode && (
        <div
          style={{
            height: 46,
            padding: "0 12px",
            borderBottom: "1px solid var(--border-subtle)",
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 8,
            background: "var(--bg-app)",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0, flex: 1 }}>
            <button
              type="button"
              aria-label="Toggle chats sidebar"
              onClick={() => setSidebarOpen((v) => !v)}
              title={sidebarOpen ? "Collapse chats sidebar" : "Expand chats sidebar"}
              style={{ padding: "5px 7px", flexShrink: 0 }}
            >
              <PanelLeft size={14} />
            </button>

            <div className="project-tab-bar" data-testid="project-tab-bar" role="tablist" aria-label="Open chat tabs">
              {openTabGroups.groups.map((group) => {
                const groupHasActive = group.tabs.some((t) => t.id === activeChat?.id);
                return (
                  <div
                    key={group.key}
                    className={`tab-project-group ${groupHasActive ? "active" : ""}`}
                    data-testid="tab-project-group"
                  >
                    <span className="tab-project-label" title={group.projectRoot || "Local chats"}>
                      <FolderOpen size={11.5} style={{ flexShrink: 0 }} />
                      <span>{group.projectName}</span>
                    </span>
                    <div className="tab-project-items">
                      {group.tabs.map((tab) => {
                        const isActive = tab.id === activeChat?.id;
                        return (
                          <div
                            key={tab.id}
                            className={`chat-tab-pill ${isActive ? "active" : ""}`}
                            data-testid={`chat-tab-${tab.id}`}
                          >
                            <button
                              type="button"
                              role="tab"
                              aria-selected={isActive}
                              className="chat-tab-btn"
                              onClick={() => onSelectChat(tab.id)}
                              title={tab.title}
                            >
                              {tab.live && (
                                <span
                                  className={`live-dot ${tab.running ? "running" : ""}`}
                                  style={{ width: 6, height: 6 }}
                                />
                              )}
                              <span className="chat-tab-title">{tab.title}</span>
                            </button>
                            {openTabGroups.totalTabs > 1 && (
                              <button
                                type="button"
                                className="chat-tab-close"
                                aria-label={`Close tab ${tab.title}`}
                                title="Close tab"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  onCloseTab(tab.id);
                                }}
                              >
                                <X size={11} />
                              </button>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  </div>
                );
              })}
              {subagents.map((sa) => (
                <div
                  key={`sa-${sa.nick}`}
                  className="chat-tab-pill"
                  data-testid={`subagent-tab-${sa.nick}`}
                  style={{ borderColor: "var(--accent-indigo-border)", background: "var(--accent-indigo-soft)", gap: 2 }}
                  title={`Subagent ${sa.nick} (${sa.adapter || "agent"}) — click to open/focus native window`}
                >
                  <button
                    type="button"
                    className="chat-tab-btn"
                    onClick={() => onFocusSlaveWindow?.(sa)}
                    style={{ gap: 5, padding: "2px 6px" }}
                  >
                    <span
                      className={`live-dot ${sa.busy ? "running" : ""}`}
                      style={{ width: 6, height: 6 }}
                    />
                    <span className="mono" style={{ fontSize: 11, color: "var(--accent-indigo-bright)" }}>
                      @{sa.nick}
                    </span>
                  </button>
                  <button
                    type="button"
                    aria-label={`Read log for ${sa.nick}`}
                    title="Inspect slave log"
                    onClick={(e) => {
                      e.stopPropagation();
                      onOpenSlaveLog?.(sa.nick);
                    }}
                    style={{ border: "none", background: "transparent", padding: "1px 4px", fontSize: 10, color: "var(--text-secondary)", cursor: "pointer" }}
                  >
                    Log
                  </button>
                  <button
                    type="button"
                    className="chat-tab-close"
                    aria-label={`Close slave ${sa.nick}`}
                    title="Close slave agent & window"
                    onClick={(e) => {
                      e.stopPropagation();
                      onCloseSlave?.(sa.nick);
                    }}
                  >
                    <X size={11} />
                  </button>
                </div>
              ))}
              <button
                type="button"
                className="tab-add-btn"
                aria-label="New chat tab"
                title="Open new chat tab"
                onClick={onNewChat}
              >
                <Plus size={13} />
              </button>
            </div>
          </div>

          <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
            {activeChat?.live && (
              <span className="pill emerald" style={{ fontSize: 10.5 }}>
                <span className={`live-dot ${activeChat.running ? "running" : ""}`} />
                {activeChat.syncMode === "shared"
                  ? "Live · Shared"
                  : activeChat.syncMode === "live_elsewhere"
                    ? "Live in TUI"
                    : "Live"}
              </span>
            )}
            {(orchestrating || subagents.length > 0) && (
              <button
                type="button"
                className="pill"
                aria-label="Spawn slave agent"
                data-testid="spawn-slave-btn"
                onClick={() => onOpenSpawnSlave?.()}
                style={{
                  fontSize: 11,
                  cursor: "pointer",
                  borderColor: "var(--accent-indigo-border)",
                  color: "var(--accent-indigo-bright)",
                  background: "var(--accent-indigo-soft)",
                }}
                title="Spawn a new slave agent in a dedicated window (/spawn)"
              >
                + Spawn
              </button>
            )}
            {monitors.length > 0 && (
              <div style={{ position: "relative" }}>
                <button
                  type="button"
                  className="pill"
                  aria-label="Active monitors"
                  data-testid="monitors-popover-trigger"
                  onClick={() => setMonitorsOpen((v) => !v)}
                  style={{ fontSize: 11, cursor: "pointer" }}
                >
                  Monitors ({monitors.length})
                </button>
                {monitorsOpen && (
                  <div className="monitors-popover" role="dialog" aria-label="Active daemon monitors">
                    <div style={{ fontSize: 11, fontWeight: 700, color: "var(--text-muted)", marginBottom: 6 }}>
                      ACTIVE MONITORS ({monitors.length})
                    </div>
                    {monitors.map((m, idx) => (
                      <div key={m.id || idx} className="monitors-popover-row">
                        <div style={{ minWidth: 0 }}>
                          <div className="mono" style={{ fontSize: 11.5, fontWeight: 600 }}>
                            {m.name || m.id}
                          </div>
                          {m.description && (
                            <div style={{ fontSize: 11, color: "var(--text-muted)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                              {m.description}
                            </div>
                          )}
                        </div>
                        {m.id && onStopMonitor && (
                          <button
                            type="button"
                            className="danger"
                            aria-label={`Stop monitor ${m.id}`}
                            onClick={() => onStopMonitor(m.id!)}
                            style={{ padding: "2px 8px", fontSize: 10.5 }}
                          >
                            Stop
                          </button>
                        )}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}
            {activeChat && (
              <button
                type="button"
                aria-label="Toggle Edit Mode"
                data-testid="edit-mode-toggle"
                onClick={() => {
                  setEditMode((v) => {
                    if (v) setEditingMsg(null);
                    return !v;
                  });
                }}
                title="Toggle Edit Mode: click any message in history to edit or delete it"
                style={{
                  padding: "4px 9px",
                  fontSize: 11,
                  borderColor: editMode ? "var(--accent-indigo)" : undefined,
                  color: editMode ? "var(--accent-indigo-bright)" : undefined,
                  background: editMode ? "var(--accent-indigo-soft)" : undefined,
                }}
              >
                <Pencil size={11} /> Edit Mode
              </button>
            )}
            <button
              type="button"
              aria-label="Toggle RAW Mode"
              data-testid="raw-mode-trigger"
              onClick={() => setRawMode((v) => !v)}
              title="Toggle RAW Mode: inspect verbatim System Prompt, Hook Injections & raw LLM payloads per turn"
              style={{
                padding: "4px 9px",
                fontSize: 11,
                borderColor: rawMode ? "var(--accent-amber)" : undefined,
                color: rawMode ? "var(--accent-amber)" : undefined,
                background: rawMode ? "var(--accent-amber-soft)" : undefined,
              }}
            >
              RAW Mode
            </button>
            {onToggleZenMode && (
              <button
                type="button"
                aria-label="Enter Zen Mode"
                data-testid="zen-mode-trigger"
                onClick={onToggleZenMode}
                title="Enter fullscreen Zen Mode (F11 / /zen)"
                style={{ padding: "4px 8px", fontSize: 11 }}
              >
                Zen
              </button>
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
        )}

        {/* Pinned Plan Flowchart Strip (stays pinned after completion until replaced or dismissed with ×) */}
        {activePlan && activePlan.active && activePlan.map_id !== dismissedPlanId && (
          <PinnedPlanBar
            plan={activePlan}
            onOpenFlowcharts={() => onOpenDashboardTab("flowcharts")}
            onDismiss={handleDismissPinnedPlan}
          />
        )}

        {/* Messages or Classic Empty State (iA Writer calm bottom-anchored editorial canvas in Zen Mode) */}
        <div
          ref={messagesScrollRef}
          onScroll={handleMessagesScroll}
          data-testid="messages-scroll-container"
          className={zenMode ? "zen-canvas" : "dot-canvas"}
          style={{
            flex: 1,
            overflowY: "auto",
            padding: zenMode ? "56px 24px 20px" : "24px 20px",
            display: "flex",
            flexDirection: "column",
          }}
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
                <button type="button" onClick={() => handleSubmitMessage("Explain the architecture of this project")}>
                  Explain architecture
                </button>
                <button type="button" onClick={() => handleSubmitMessage("Plan a new feature step by step")}>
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
            <div
              ref={messagesContentRef}
              className={zenMode ? "zen-message-stack" : "chat-column"}
              data-testid={zenMode ? "zen-message-stack" : undefined}
              style={{ display: "flex", flexDirection: "column", gap: 12 }}
            >
              {rawMode && (
                <div className="raw-mode-banner" data-testid="raw-mode-banner">
                  <span>RAW Mode — showing verbatim System Prompt, Hook Injections &amp; raw LLM I/O payloads</span>
                  <button
                    type="button"
                    onClick={() => setRawMode(false)}
                    style={{ padding: "2px 8px", fontSize: 11 }}
                  >
                    Exit RAW Mode
                  </button>
                </div>
              )}
              {(zenMode
                ? activeChat.running && (activeChat.streamingText || activeChat.thinkingText)
                  ? []
                  : activeChat.messages.slice(-1)
                : activeChat.messages
              ).map((msg) => {
                const wrapEditable = (node: ReactNode) =>
                  editMode ? (
                    <div
                      key={msg.id}
                      className="edit-mode-card"
                      data-testid={`edit-msg-${msg.id}`}
                      role="button"
                      tabIndex={0}
                      onClick={(e) => {
                        e.stopPropagation();
                        setEditingMsg(msg);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          setEditingMsg(msg);
                        }
                      }}
                    >
                      <span className="edit-mode-badge">Click to edit</span>
                      {node}
                    </div>
                  ) : (
                    node
                  );

                if (msg.role === "tool") {
                  const mapMeta = msg.mapId ? inlineMapMeta.get(msg.mapId) : undefined;
                  return wrapEditable(
                    <ToolCallCard
                      key={msg.id}
                      msg={msg}
                      ctx={activeProject && dataDir ? { data_dir: dataDir, root: activeProject.root } : null}
                      showInlineMap={mapMeta ? mapMeta.firstMsgId === msg.id : true}
                      mapRevision={mapMeta?.revision ?? 1}
                      onOpenDashboardTab={onOpenDashboardTab}
                    />
                  );
                }

                if (msg.role === "hook") {
                  return <HookCard key={msg.id} msg={msg} />;
                }

                if (msg.role === "callback") {
                  return wrapEditable(<CallbackCard key={msg.id} msg={msg} />);
                }

                if (msg.role === "user") {
                  return wrapEditable(
                    <div
                      key={msg.id}
                      style={{
                        display: "flex",
                        flexDirection: "column",
                        alignItems: zenMode ? "stretch" : "flex-end",
                      }}
                    >
                      <div
                        className={zenMode ? "zen-user-card" : undefined}
                        style={
                          zenMode
                            ? {
                                width: "100%",
                                padding: "12px 16px",
                                borderRadius: 12,
                                background: "rgba(255, 255, 255, 0.03)",
                                border: "1px solid var(--border-subtle)",
                                whiteSpace: "pre-wrap",
                                lineHeight: 1.65,
                              }
                            : {
                                maxWidth: "82%",
                                padding: "10px 14px",
                                borderRadius: 14,
                                background: "var(--bg-elevated)",
                                border: `1px solid ${selectedMsgIds.has(msg.id) ? "var(--accent-emerald)" : "var(--border-strong)"}`,
                                whiteSpace: "pre-wrap",
                                lineHeight: 1.55,
                              }
                        }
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

                if (msg.kind === "turn_prompt") {
                  if (!rawMode) return null;
                  return (
                    <details
                      key={msg.id}
                      open
                      data-testid="raw-turn-prompt-card"
                      style={{
                        width: "100%",
                        padding: "10px 14px",
                        borderRadius: 10,
                        border: "1px dashed var(--accent-amber)",
                        background: "var(--bg-surface)",
                        fontSize: 12,
                      }}
                    >
                      <summary style={{ cursor: "pointer", fontWeight: 600, color: "var(--accent-amber)" }}>
                        {msg.meta || "RAW Turn Prompt"}
                      </summary>
                      <pre
                        className="mono"
                        style={{
                          marginTop: 8,
                          whiteSpace: "pre-wrap",
                          wordBreak: "break-word",
                          maxHeight: 420,
                          overflow: "auto",
                          fontSize: 11,
                          color: "var(--text-secondary)",
                        }}
                      >
                        {msg.text}
                      </pre>
                    </details>
                  );
                }

                return wrapEditable(
                  <div key={msg.id} className={zenMode ? "zen-entry" : undefined} style={{ display: "flex", flexDirection: "column", alignItems: "flex-start" }}>
                    <div
                      className={zenMode ? "zen-editorial-card" : undefined}
                      style={
                        zenMode
                          ? { width: "100%" }
                          : {
                              width: "100%",
                              padding: "14px 18px",
                              borderRadius: 14,
                              background: msg.role === "system" ? "var(--bg-surface)" : "var(--bg-card)",
                              border: `1px solid ${selectedMsgIds.has(msg.id) ? "var(--accent-emerald)" : "var(--border-subtle)"}`,
                            }
                      }
                    >
                      <div
                        className={zenMode ? "zen-meta-row" : undefined}
                        style={{
                          fontSize: 11,
                          color: "var(--text-muted)",
                          marginBottom: zenMode ? 10 : 8,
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
                          {!editMode && (
                            <div className={zenMode ? "zen-hover-actions" : undefined}>
                              <MessageActionBar
                                text={msg.text}
                                selected={selectedMsgIds.has(msg.id)}
                                onToggleSelect={() => toggleSelectMsg(msg.id)}
                                onExportMd={() => handleExportSingle(msg)}
                              />
                            </div>
                          )}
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

              {/* Live Activity & Streaming Bubble (activity indicator ALWAYS pinned below streaming text!) */}
              {(activeChat.running || activeChat.streamingText || activeChat.thinkingText) && (
                <div style={{ display: "flex", flexDirection: "column", gap: 8 }} data-testid="streaming-bubble">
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
                  {activeChat.running && liveActivityLabel && (
                    <div className="activity-bar" data-testid="live-activity-bar">
                      <Loader2 size={14} color="var(--accent-amber)" className="spin" style={{ flexShrink: 0 }} />
                      <span style={{ color: "var(--accent-amber)", fontWeight: 500 }}>{liveActivityLabel}</span>
                    </div>
                  )}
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

        {/* Sticky Pinned Approval Bar + Multi-Select Export Bar + Bottom Composer */}
        <div
          className={zenMode ? "zen-composer-dock" : undefined}
          style={{
            padding: zenMode ? "10px 24px 28px" : "0 20px 18px",
            display: "flex",
            flexDirection: "column",
            gap: 8,
          }}
        >
          {showScrollDown && (
            <button
              type="button"
              className="jump-bottom-btn"
              data-testid="jump-to-bottom"
              onClick={() => scrollToBottom(false)}
            >
              <ChevronDown size={13} /> Jump to bottom
            </button>
          )}
          {subagents
            .filter((sa) => sa.pending_permission && (sa.pending_permission.tool || sa.pending_permission.summary))
            .map((sa) => (
              <div
                key={`sa-ask-${sa.nick}`}
                className="chat-column ask-card"
                data-testid="subagent-permission-relay"
                style={{ borderColor: "var(--accent-indigo)" }}
              >
                <div style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 700, fontSize: 12.5 }}>
                  <Shield size={14} color="var(--accent-indigo-bright)" />
                  <span>Subagent @{sa.nick} requests:</span>
                  <span className="mono">{sa.pending_permission?.tool || "tool"}</span>
                </div>
                {sa.pending_permission?.summary && (
                  <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>{sa.pending_permission.summary}</div>
                )}
                <div style={{ display: "flex", gap: 8 }}>
                  <button
                    type="button"
                    className="primary"
                    onClick={() => onAnswerSubagentPermission?.(sa.nick, "once")}
                  >
                    Allow once
                  </button>
                  <button
                    type="button"
                    className="emerald"
                    onClick={() => onAnswerSubagentPermission?.(sa.nick, "always")}
                  >
                    Always
                  </button>
                  <button
                    type="button"
                    className="danger"
                    onClick={() => onAnswerSubagentPermission?.(sa.nick, "deny")}
                  >
                    Deny
                  </button>
                </div>
              </div>
            ))}

          {activeChat && activeChat.mode !== "chat" && (
            <div
              className={`pipeline-mode-strip mode-${activeChat.mode}`}
              data-testid="pipeline-mode-strip"
              data-mode={activeChat.mode}
            >
              <div className="pipeline-mode-left">
                <span className="pipeline-mode-dot" />
                <span className="pipeline-mode-label">
                  {activeChat.mode === "research"
                    ? "RESEARCH PIPELINE"
                    : activeChat.mode === "plan"
                    ? "PLANNING PIPELINE"
                    : "DEBUG PIPELINE"}
                </span>
                <span className="pipeline-mode-hint">
                  {activeChat.mode === "research"
                    ? "Strict read-only · findings auto-tagged #research · zero code or planning"
                    : activeChat.mode === "plan"
                    ? "Planning only · journal todos, maps & plan-chain flowchart"
                    : "Step-by-step execution, tests, callbacks & verification"}
                </span>
              </div>
              <div className="pipeline-mode-stepper" aria-label="Pipeline stages">
                {(["research", "plan", "debug"] as const).map((st, idx) => {
                  const order = { chat: 0, research: 1, plan: 2, debug: 3 }[activeChat.mode];
                  const stNum = idx + 1;
                  const cls = order === stNum ? `current stage-${st}` : order > stNum ? "done" : "";
                  const label = st === "research" ? "1. Research" : st === "plan" ? "2. Plan" : "3. Debug";
                  return (
                    <span key={st} style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
                      <span className={`pipeline-stage-pill ${cls}`}>{label}</span>
                      {idx < 2 && <span style={{ opacity: 0.45 }}>→</span>}
                    </span>
                  );
                })}
              </div>
            </div>
          )}

          {activeChat?.pendingAsk && (() => {
            const isResearchExit = /research_exit/i.test(activeChat.pendingAsk.toolName);
            const isPlanOrProtocol = !isResearchExit && /plan_exit|protocol/i.test(activeChat.pendingAsk.toolName);
            return (
              <div
                className="chat-column ask-card"
                data-testid={isResearchExit ? "research-exit-card" : "pending-ask-card"}
                style={{
                  borderColor: isResearchExit
                    ? "#38bdf8"
                    : isPlanOrProtocol
                    ? "var(--accent-indigo)"
                    : "var(--accent-amber-border)",
                  boxShadow: "0 -6px 20px rgba(0, 0, 0, 0.22)",
                }}
              >
                <div style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 700, fontSize: 13 }}>
                  <Shield
                    size={14}
                    color={
                      isResearchExit
                        ? "#38bdf8"
                        : isPlanOrProtocol
                        ? "var(--accent-indigo-bright)"
                        : "var(--accent-amber)"
                    }
                  />
                  {isResearchExit
                    ? "Research Pipeline Complete:"
                    : isPlanOrProtocol
                    ? "Plan / Protocol Approval:"
                    : "Approval Required:"}{" "}
                  <span className="mono">{activeChat.pendingAsk.toolName}</span>
                </div>
                <div
                  className="mono"
                  style={{
                    fontSize: 12,
                    color: "var(--text-secondary)",
                    whiteSpace: "pre-wrap",
                    maxHeight: 112,
                    overflowY: "auto",
                  }}
                >
                  {activeChat.pendingAsk.summary}
                </div>
                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  {isResearchExit ? (
                    <>
                      <button
                        type="button"
                        className="primary"
                        onClick={() => onAnswerAsk(activeChat.id, "always")}
                      >
                        <Check size={13} /> Approve &amp; Start Planning
                      </button>
                      <button
                        type="button"
                        className="emerald"
                        onClick={() => onAnswerAsk(activeChat.id, "once")}
                      >
                        Finish Research Only
                      </button>
                      <button
                        type="button"
                        className="danger"
                        onClick={() => onAnswerAsk(activeChat.id, "deny")}
                      >
                        Keep Researching
                      </button>
                    </>
                  ) : isPlanOrProtocol ? (
                    <>
                      <button
                        type="button"
                        className="emerald"
                        onClick={() => onAnswerAsk(activeChat.id, "once")}
                      >
                        <Check size={13} /> Approve Plan
                      </button>
                      <button
                        type="button"
                        className="danger"
                        onClick={() => onAnswerAsk(activeChat.id, "deny")}
                      >
                        Reject
                      </button>
                    </>
                  ) : (
                    <>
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
                    </>
                  )}
                </div>
              </div>
            );
          })()}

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

          {editMode ? (
            <div className="chat-column edit-mode-bar" data-testid="edit-mode-bar">
              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <Pencil size={14} color="var(--accent-indigo-bright)" />
                <span>
                  <strong>Edit Mode</strong> — hover and click any message in the conversation to edit or delete it.
                </span>
              </div>
              <button
                type="button"
                className="primary"
                data-testid="exit-edit-mode-btn"
                onClick={() => {
                  setEditMode(false);
                  setEditingMsg(null);
                }}
              >
                <Check size={13} /> Done Editing
              </button>
            </div>
          ) : (
            <ChatComposer
              activeChat={activeChat}
              activeProject={activeProject}
              authorizedAdapters={authorizedAdapters}
              pendingAttachments={pendingAttachments}
              isDragging={isDragging}
              onAttachClick={() => void handleAttachClick()}
              onIngestFiles={(files) => void ingestBrowserFiles(files)}
              onRemoveAttachment={handleRemoveAttachment}
              onOpenLightbox={setLightboxSrc}
              onSubmitMessage={handleSubmitMessage}
              onStopChat={onStopChat}
              onAdapterChange={onAdapterChange}
              onUnqueueLast={activeChat && onUnqueueLast ? () => onUnqueueLast(activeChat.id) : undefined}
              onTranscribeVoice={onTranscribeVoice}
            />
          )}
        </div>
      </section>

      {editingMsg && activeChat && (
        <MessageEditorModal
          message={editingMsg}
          onSave={(msgId, newText) => {
            onUpdateMessage?.(activeChat.id, msgId, newText);
            setEditingMsg(null);
          }}
          onDelete={(msgId) => {
            onDeleteMessage?.(activeChat.id, msgId);
            setEditingMsg(null);
          }}
          onClose={() => setEditingMsg(null)}
        />
      )}

      {/* Redesigned Utilitarian Project Inspector (hidden in Zen Mode) */}
      {showInspector && !zenMode && (
        <ProjectInspector
          dataDir={dataDir}
          activeProject={activeProject}
          hooks={hooks}
          fallbackJournal={journal}
          verifierGate={verifierGate}
          onClose={() => setShowInspector(false)}
        />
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
