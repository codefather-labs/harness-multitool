import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import {
  BookOpen,
  Bot,
  FolderOpen,
  Gamepad2,
  GitBranch,
  MessageSquare,
  Monitor,
  Moon,
  Network,
  Search,
  Settings,
  Share2,
  Sun,
} from "lucide-react";
import { useTheme } from "./lib/theme";
import {
  ADAPTER_MODELS,
  answerOrchestraPermission,
  approveAndSubscribeCallback,
  chatAnswer,
  chatAttach,
  chatDumpZip,
  chatLoadZip,
  chatPollEvents,
  chatSend,
  chatStop,
  closeRoom,
  closeSlaveWindow,
  computerResume,
  computerStop,
  createEmptyChat,
  createHookBridge,
  dashboardTunnelAction,
  deleteChatSession,
  deleteHookBridge,
  downloadVoiceModel,
  fetchAuthorizedModels,
  fetchChatEditCards,
  fetchDaemonStatus,
  fetchDashboardSnapshot,
  fetchHooks,
  fetchOrchestraState,
  fetchProjectCallbacks,
  fetchProjectDashboardUrl,
  fetchProjectSessionMessages,
  fetchProjectSessions,
  fetchProviderAuthStatus,
  fetchRoomsList,
  fetchRouterRules,
  fetchSettingsSnapshot,
  fetchSkillsList,
  getDefaultDataDir,
  initProjectScaffold,
  inspectProject,
  installChromeBridge,
  isTauriRuntime,
  leaveSession,
  manageProfile,
  manageTeam,
  migrateJournalStorage,
  notifyRelaunchCallback,
  orchestraCloseSlave,
  orchestraReadSlave,
  orchestraSpawnSlave,
  orchestraToggle,
  pickChatZip,
  pickProjectFolder,
  postRoomMessage,
  providerOauthLogin,
  providerOauthLogout,
  providerToAdapterKind,
  readRoom,
  reloadProjectCallbacks,
  saveChatEdit,
  saveCommsAdminSettings,
  saveProviderApiKey,
  saveRouterRules,
  saveSettingsDefaults,
  sendSessionControl,
  setWindowFullscreen,
  spawnSlaveWindow,
  stopMonitor,
  syncMcpServers,
  takeRelaunchState,
  telegramMeshStepDown,
  testVoiceStatus,
  toggleHookBridge,
  transcribeVoiceAudio,
  type AdapterKind,
  type AttachmentItem,
  type AuthorizedAdapter,
  type ChatEditCard,
  type ChatSession,
  type DaemonStatus,
  type DashboardTunnelState,
  type HookScope,
  type JournalItem,
  type MessageHookItem,
  type OpenedProject,
  type OrchestraRoom,
  type OrchestraSubagent,
  type ProjectCallbackInfo,
  type ProviderAuthItem,
  type RelaunchState,
  type RoomMessage,
  type RouterRuleItem,
  type SettingsDefaultsPatch,
  type SettingsSnapshot,
  type ToastItem,
  type VerifierGateStatus,
} from "./lib/ipc";
import { UltimatoolLogo } from "./components/UltimatoolLogo";
import { Workspace } from "./components/Workspace";
import { SettingsCenter, SETTINGS_SECTIONS, type SettingsSection } from "./components/SettingsCenter";
import { CommandPalette, type DashboardFocusKind } from "./components/CommandPalette";
import { Notifications } from "./components/Notifications";
import { ChatEditModal, LeaveModal, RoomsModal, SlaveLogModal, SpawnSlaveModal } from "./components/Overlays";
import { SlaveWindow, type SlaveWindowParams } from "./components/SlaveWindow";

export type DashboardTab = "updates" | "journal" | "mindmaps" | "flowcharts" | "games" | "agents" | "prompts";
export type AppView = "chat" | DashboardTab | "settings";

const DASHBOARD_TABS: Array<{ id: DashboardTab; label: string; description: string; Icon: typeof Share2 }> = [
  { id: "updates", label: "Updates", description: "3D helix knowledge graph, commits, timeline playback & export", Icon: Share2 },
  { id: "journal", label: "Journal", description: "Full project journal entries, commits, flags & search", Icon: BookOpen },
  { id: "mindmaps", label: "Mind maps", description: "3D map galaxy, agent-style search & interactive SVG mind maps", Icon: Network },
  { id: "flowcharts", label: "Flowcharts", description: "Live SVG pipeline & architecture flowcharts with zoom & export", Icon: GitBranch },
  { id: "games", label: "Games", description: "Live multi-agent games & Texas Hold'em tables", Icon: Gamepad2 },
  { id: "prompts", label: "Prompts", description: "Inspect & live-edit all LLM prompts, rules, hooks & augmentations", Icon: BookOpen },
  { id: "agents", label: "Agents", description: "Live agent conversations & session logs", Icon: Bot },
];

const isDashboardTab = (v: AppView): v is DashboardTab =>
  v === "updates" || v === "journal" || v === "mindmaps" || v === "flowcharts" || v === "games" || v === "agents";

const PROJECTS_KEY = "ultimatool-opened-projects";
const PINNED_CHATS_KEY = "ultimatool-pinned-chats";
const RENAMED_CHATS_KEY = "ultimatool-renamed-chats";

function loadStringSet(key: string): Set<string> {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return new Set();
    const arr = JSON.parse(raw);
    return Array.isArray(arr) ? new Set(arr.map(String)) : new Set();
  } catch {
    return new Set();
  }
}

function loadStringMap(key: string): Record<string, string> {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return {};
    const obj = JSON.parse(raw);
    return obj && typeof obj === "object" ? (obj as Record<string, string>) : {};
  } catch {
    return {};
  }
}

/**
 * Merges persisted transcript messages with any pending optimistic user messages (`u-opt-*`)
 * so messages sent by the user NEVER vanish before the daemon flushes them to JSONL (journal#2861).
 */
function mergeWithOptimistic(
  persisted: import("./lib/ipc").ChatMessage[],
  prevMessages: import("./lib/ipc").ChatMessage[]
): import("./lib/ipc").ChatMessage[] {
  const optimistic = prevMessages.filter((m) => m.id.startsWith("u-opt-"));
  if (optimistic.length === 0) return persisted;
  const recentPersistedTexts = new Set(
    persisted
      .slice(-15)
      .filter((m) => m.role === "user" || m.role === "callback")
      .map((m) => m.text.trim())
  );
  const stillPending = optimistic.filter((m) => !recentPersistedTexts.has(m.text.trim()));
  if (stillPending.length === 0) return persisted;
  return [...persisted, ...stillPending];
}

function loadSavedProjects(): OpenedProject[] {
  try {
    const raw = localStorage.getItem(PROJECTS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

export default function App() {
  const slaveParams: SlaveWindowParams | null = (() => {
    if (typeof window === "undefined") return null;
    const qs = new URLSearchParams(window.location.search);
    if (qs.get("slave") !== "1") return null;
    const taskRaw = qs.get("task");
    return {
      nick: qs.get("nick") || "worker",
      sessionId: qs.get("session") || "",
      projectRoot: qs.get("root") || ".",
      adapter: qs.get("adapter") || "",
      model: qs.get("model") || "",
      taskId: taskRaw && Number(taskRaw) > 0 ? Number(taskRaw) : undefined,
    };
  })();

  if (slaveParams) {
    return <SlaveWindow params={slaveParams} />;
  }

  return <MainApp />;
}

function MainApp() {
  const { preference, resolved, setPreference, cycleTheme } = useTheme();
  const [view, setView] = useState<AppView>("chat");
  const [dataDir, setDataDir] = useState<string>("");
  const [daemon, setDaemon] = useState<DaemonStatus>({ connected: false });

  const [projects, setProjects] = useState<OpenedProject[]>(loadSavedProjects);
  const [activeProjectRoot, setActiveProjectRoot] = useState<string | null>(null);
  const [showOpenModal, setShowOpenModal] = useState(false);
  const [projectPathInput, setProjectPathInput] = useState("");

  const [chats, setChats] = useState<ChatSession[]>(() => [createEmptyChat()]);
  const [activeChatId, setActiveChatId] = useState<string>(() => chats[0]?.id ?? "");
  const [openTabIds, setOpenTabIds] = useState<string[]>(() => (chats[0]?.id ? [chats[0].id] : []));
  const [authorizedAdapters, setAuthorizedAdapters] = useState<AuthorizedAdapter[]>([]);
  const lastEventSeqRef = useRef<number>(0);
  const nextSessionTabRef = useRef<number>(100);
  const pendingRelaunchRef = useRef<RelaunchState | null>(null);

  const [hooks, setHooks] = useState<MessageHookItem[]>([]);
  const [journal, setJournal] = useState<JournalItem[]>([]);
  const [verifierGate, setVerifierGate] = useState<VerifierGateStatus | undefined>(undefined);
  const [dashboardUrl, setDashboardUrl] = useState<string | null>(null);
  const [dashboardMounted, setDashboardMounted] = useState<boolean>(false);
  const [initialDashTab, setInitialDashTab] = useState<DashboardTab>("updates");
  const [settingsSnapshot, setSettingsSnapshot] = useState<SettingsSnapshot | null>(null);
  const [settingsSection, setSettingsSection] = useState<SettingsSection>("Provider");
  const [projectCallbacks, setProjectCallbacks] = useState<ProjectCallbackInfo[]>([]);
  const [sessionCallbackUrl, setSessionCallbackUrl] = useState<string | null>(null);
  const [providerAuth, setProviderAuth] = useState<ProviderAuthItem[]>([]);
  const [tunnelState, setTunnelState] = useState<DashboardTunnelState>({ open: false });
  const [routerRules, setRouterRules] = useState<RouterRuleItem[]>([]);
  const [paletteOpen, setPaletteOpen] = useState<boolean>(false);
  const [zenMode, setZenMode] = useState<boolean>(false);
  const [leaveModalChatId, setLeaveModalChatId] = useState<string | null>(null);
  const [chatEditState, setChatEditState] = useState<{ sessionId: string; title: string; cards: ChatEditCard[] } | null>(null);
  const [roomsOpen, setRoomsOpen] = useState<boolean>(false);
  const [rooms, setRooms] = useState<OrchestraRoom[]>([]);
  const [activeRoomId, setActiveRoomId] = useState<string | null>(null);
  const [roomMessages, setRoomMessages] = useState<RoomMessage[]>([]);
  const [subagents, setSubagents] = useState<OrchestraSubagent[]>([]);
  const [orchestrating, setOrchestrating] = useState<boolean>(false);
  const [spawnModalOpen, setSpawnModalOpen] = useState<boolean>(false);
  const [slaveLogState, setSlaveLogState] = useState<{ nick: string; log: string; loading: boolean } | null>(null);
  const spawnedSlaveWindowsRef = useRef<Set<string>>(new Set());
  const dashFrameRef = useRef<HTMLIFrameElement | null>(null);
  const pendingFocusRef = useRef<{ kind: DashboardFocusKind; id: number; nodeId?: number } | null>(null);
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const activeProject = projects.find((p) => p.root === activeProjectRoot) ?? null;

  useEffect(() => {
    try {
      localStorage.setItem(PROJECTS_KEY, JSON.stringify(projects));
    } catch {
      // ignore storage errors
    }
  }, [projects]);

  useEffect(() => {
    let alive = true;
    (async () => {
      const dir = await getDefaultDataDir();
      if (!alive || !dir) return;
      setDataDir(dir);
      const [st, handoff] = await Promise.all([
        fetchDaemonStatus(dir),
        takeRelaunchState(dir),
      ]);
      if (!alive) return;
      setDaemon(st);
      if (handoff) {
        if (handoff.theme === "dark" || handoff.theme === "light" || handoff.theme === "system") {
          setPreference(handoff.theme);
        }
        const tab = handoff.active_tab;
        if (
          tab === "chat" ||
          tab === "settings" ||
          tab === "updates" ||
          tab === "journal" ||
          tab === "mindmaps" ||
          tab === "flowcharts" ||
          tab === "games" ||
          tab === "agents"
        ) {
          setView(tab);
          if (isDashboardTab(tab)) {
            setInitialDashTab(tab);
            setDashboardMounted(true);
          }
        }
        if (handoff.project_root) {
          pendingRelaunchRef.current = handoff;
          const inspected = await inspectProject(handoff.project_root);
          if (!alive) return;
          setProjects((prev) => {
            const exists = prev.some((p) => p.root === inspected.root);
            return exists
              ? prev.map((p) => (p.root === inspected.root ? inspected : p))
              : [inspected, ...prev];
          });
          setActiveProjectRoot(inspected.root);
        } else if (handoff.callback_url) {
          void notifyRelaunchCallback(
            handoff.callback_url,
            "ultimatool-reload",
            "Harness Ultimatool relaunched (no project_root specified)."
          );
        }
      }
    })();
    return () => {
      alive = false;
    };
  }, [setPreference]);

  const handleSaveSettingsDefaults = useCallback(
    async (patch: SettingsDefaultsPatch) => {
      const root = activeProject?.root || ".";
      if (!dataDir) {
        setSettingsSnapshot((prev) => ({
          ...prev,
          provider: {
            ...prev?.provider,
            ...(patch.provider ? { provider: patch.provider } : {}),
            ...(patch.model ? { model: patch.model } : {}),
            ...(patch.prompt_load ? { prompt_load: patch.prompt_load } : {}),
            ...(patch.hooks_off ? { hooks_off: patch.hooks_off } : {}),
          },
          policy: {
            ...prev?.policy,
            ...(patch.plan_first ? { plan_first: patch.plan_first } : {}),
          },
        }));
        return;
      }
      const updated = await saveSettingsDefaults({ data_dir: dataDir, root }, patch);
      if (updated) {
        setSettingsSnapshot(updated);
      } else {
        setSettingsSnapshot((prev) => ({
          ...prev,
          provider: {
            ...prev?.provider,
            ...(patch.provider ? { provider: patch.provider } : {}),
            ...(patch.model ? { model: patch.model } : {}),
            ...(patch.prompt_load ? { prompt_load: patch.prompt_load } : {}),
            ...(patch.hooks_off ? { hooks_off: patch.hooks_off } : {}),
          },
          policy: {
            ...prev?.policy,
            ...(patch.plan_first ? { plan_first: patch.plan_first } : {}),
          },
        }));
      }
      const tid = `cfg-${Date.now()}`;
      setToasts((prev) => [
        ...prev.slice(-2),
        { id: tid, kind: "system", title: "Defaults saved", text: "Updated config.toml defaults." },
      ]);
      setTimeout(() => {
        if (typeof window === "undefined") return;
        setToasts((prev) => prev.filter((t) => t.id !== tid));
      }, 2500);
    },
    [activeProject?.root, dataDir]
  );

  // Load live settings snapshot lazily when Settings view is active.
  const refreshSettings = useCallback(async () => {
    if (!dataDir) return;
    const root = activeProject?.root || ".";
    const ctx = { data_dir: dataDir, root };
    const [snap, authList, rulesList] = await Promise.all([
      fetchSettingsSnapshot(ctx),
      fetchProviderAuthStatus(ctx),
      fetchRouterRules(ctx),
    ]);
    if (snap) setSettingsSnapshot(snap);
    setProviderAuth(authList);
    setRouterRules(rulesList);
  }, [dataDir, activeProject]);

  useEffect(() => {
    if (view === "settings") {
      void refreshSettings();
    }
  }, [view, refreshSettings]);

  // Reset lazy dashboard mount when active project changes.
  useEffect(() => {
    setDashboardMounted(false);
  }, [activeProject?.root]);

  const refreshProjectData = useCallback(async () => {
    if (!activeProject || !dataDir) {
      setJournal([]);
      setVerifierGate(undefined);
      setDashboardUrl(null);
      return;
    }
    const ctx = { data_dir: dataDir, root: activeProject.root };
    const [dash, loadedHooks, loadedSessions, authModels, liveDashUrl] = await Promise.all([
      fetchDashboardSnapshot(ctx),
      fetchHooks(ctx),
      fetchProjectSessions(ctx),
      fetchAuthorizedModels(ctx),
      fetchProjectDashboardUrl(ctx),
    ]);
    setDaemon((prev) => ({ ...prev, connected: dash.connected || authModels.connected }));
    if (authModels.adapters.length > 0) {
      setAuthorizedAdapters(authModels.adapters);
    }
    setDashboardUrl(liveDashUrl);
    void fetchOrchestraState(ctx).then((st) => {
      setOrchestrating(st.orchestrating);
      setSubagents(st.subagents);
    });
    setJournal([...dash.pending, ...dash.inProgress, ...dash.verified]);
    setVerifierGate(dash.verifierGate);
    setHooks(loadedHooks);

    const relaunch = pendingRelaunchRef.current;
    const relaunchMatches =
      relaunch !== null &&
      (!relaunch.project_root || relaunch.project_root === activeProject.root);

    if (loadedSessions.length > 0) {
      const pinnedSet = loadStringSet(PINNED_CHATS_KEY);
      const renamedMap = loadStringMap(RENAMED_CHATS_KEY);
      const preferredIdx =
        relaunchMatches && relaunch?.session_id
          ? Math.max(
              0,
              loadedSessions.findIndex((s) => s.id === relaunch.session_id)
            )
          : 0;
      const targetSession = loadedSessions[preferredIdx];
      const targetLoaded = await fetchProjectSessionMessages(ctx, targetSession.id, 150);
      const mapped: ChatSession[] = loadedSessions.map((s, idx) => {
        const chatKey = `session:${s.id}`;
        const adapter = providerToAdapterKind(s.adapter, s.model);
        const displayTitle =
          renamedMap[chatKey] ||
          (s.nick
            ? s.title && s.title !== s.nick
              ? `${s.nick} · ${s.title}`
              : s.nick
            : s.title);
        const act = idx === preferredIdx ? targetLoaded.activity : undefined;
        return {
          id: chatKey,
          tabId: nextSessionTabRef.current++,
          sessionId: s.id,
          nick: s.nick,
          title: displayTitle,
          projectRoot: activeProject.root,
          adapter,
          provider: s.adapter,
          model: s.model || ADAPTER_MODELS[adapter],
          mode: "chat",
          messages: idx === preferredIdx ? targetLoaded.messages : [],
          loaded: idx === preferredIdx,
          live: Boolean(s.live),
          running: act ? act.running : Boolean(s.running),
          pinned: pinnedSet.has(chatKey),
          activityPhase: act?.phase,
          activeTool: act?.active_tool ?? undefined,
          thinkingText: act?.live_thinking ?? undefined,
          streamingText: act?.live_text ?? undefined,
          lastUsage: act?.usage ?? undefined,
          syncMode: s.live ? "live_elsewhere" : undefined,
          lastMs: s.last_ms,
        };
      });
      setChats((prev) => {
        // Preserve all chats belonging to OTHER projects so multi-project open tabs never vanish.
        const otherProjectChats = prev.filter((c) => c.projectRoot !== activeProject.root);
        const localOnlyInProject = prev.filter(
          (c) => !c.sessionId && c.projectRoot === activeProject.root && c.messages.length > 0
        );
        const byId = new Map(prev.map((c) => [c.id, c]));
        const merged = mapped.map((m) => {
          const existing = byId.get(m.id);
          if (existing) {
            return {
              ...m,
              tabId: existing.tabId,
              pinned: existing.pinned ?? m.pinned,
              syncMode: existing.syncMode ?? m.syncMode,
              streamingText: m.streamingText ?? existing.streamingText,
              thinkingText: m.thinkingText ?? existing.thinkingText,
              toolCalls: existing.toolCalls,
              pendingAsk: existing.pendingAsk,
              messages: existing.loaded && !m.loaded
                ? existing.messages
                : mergeWithOptimistic(m.messages, existing.messages),
              loaded: existing.loaded || m.loaded,
            };
          }
          return m;
        });
        return [...merged, ...localOnlyInProject, ...otherProjectChats];
      });
      const targetChatKey = `session:${targetSession.id}`;
      setActiveChatId((current) => {
        if (relaunchMatches && relaunch?.session_id) {
          return targetChatKey;
        }
        // Keep current chat if it is already an open real session (e.g. user is browsing another project in sidebar).
        if (current.startsWith("session:")) {
          return current;
        }
        return targetChatKey;
      });
      setOpenTabIds((prevTabs) => {
        // Drop empty unattached placeholder tabs when a real project session opens.
        const cleaned = prevTabs.filter((id) => id.startsWith("session:"));
        if (relaunchMatches && relaunch?.session_id) {
          return cleaned.includes(targetChatKey) ? cleaned : [...cleaned, targetChatKey];
        }
        if (cleaned.length > 0) {
          return cleaned;
        }
        return [targetChatKey];
      });
      // Attach the target session via CON-249 shared mirroring so TUI & Ultimatool stream live.
      const targetMapped = mapped[preferredIdx];
      if (targetMapped?.sessionId) {
        if (relaunchMatches) {
          pendingRelaunchRef.current = null;
        }
        void chatAttach(ctx, targetMapped.tabId, targetMapped.sessionId).then((res) => {
          if (res.ok && res.mode) {
            const isRunning = Boolean(res.attached);
            setChats((prev) =>
              prev.map((c) =>
                c.id === targetMapped.id
                  ? {
                      ...c,
                      syncMode: res.mode,
                      running: isRunning,
                      ...(isRunning
                        ? {}
                        : {
                            activityPhase: "idle" as const,
                            activeTool: undefined,
                            thinkingText: undefined,
                            streamingText: undefined,
                          }),
                    }
                  : c
              )
            );
          }
          if (relaunchMatches && relaunch?.callback_url) {
            void notifyRelaunchCallback(
              relaunch.callback_url,
              "ultimatool-reload",
              `Harness Ultimatool reloaded and attached session ${targetMapped.sessionId} (${res.mode ?? "ready"}) in ${activeProject.root}`
            );
          }
        });
      }
    } else if (relaunchMatches) {
      pendingRelaunchRef.current = null;
      if (relaunch?.callback_url) {
        void notifyRelaunchCallback(
          relaunch.callback_url,
          "ultimatool-reload",
          `Harness Ultimatool reloaded and opened project ${activeProject.root}`
        );
      }
    }
  }, [activeProject, dataDir]);

  const handleSelectChat = useCallback(
    async (chatId: string) => {
      setActiveChatId(chatId);
      setOpenTabIds((prev) => (prev.includes(chatId) ? prev : [...prev, chatId]));
      const target = chats.find((c) => c.id === chatId);
      if (target?.projectRoot && target.projectRoot !== activeProjectRoot) {
        setActiveProjectRoot(target.projectRoot);
      }
      const targetRoot = target?.projectRoot || activeProject?.root;
      if (!target?.sessionId || !targetRoot || !dataDir) return;
      const ctx = { data_dir: dataDir, root: targetRoot };
      if (!target.loaded) {
        const loaded = await fetchProjectSessionMessages(ctx, target.sessionId, 150);
        setChats((prev) =>
          prev.map((c) =>
            c.id === chatId
              ? {
                  ...c,
                  messages: mergeWithOptimistic(loaded.messages, c.messages),
                  loaded: true,
                  running: loaded.activity.running,
                  activityPhase: loaded.activity.phase,
                  activeTool: loaded.activity.active_tool ?? undefined,
                  thinkingText: loaded.activity.live_thinking ?? undefined,
                  streamingText: loaded.activity.live_text ?? undefined,
                  lastUsage: loaded.activity.usage ?? c.lastUsage,
                }
              : c
          )
        );
      }
      if (target.syncMode !== "shared" && target.syncMode !== "owned") {
        const attached = await chatAttach(ctx, target.tabId, target.sessionId);
        if (attached.ok && attached.mode) {
          const isRunning = Boolean(attached.attached);
          setChats((prev) =>
            prev.map((c) =>
              c.id === chatId
                ? {
                    ...c,
                    syncMode: attached.mode,
                    running: isRunning,
                    ...(isRunning
                      ? {}
                      : {
                          activityPhase: "idle" as const,
                          activeTool: undefined,
                          thinkingText: undefined,
                          streamingText: undefined,
                        }),
                  }
                : c
            )
          );
        }
      }
    },
    [chats, activeProject, activeProjectRoot, dataDir]
  );

  const handleCloseTab = useCallback(
    (chatId: string) => {
      setOpenTabIds((prev) => {
        const next = prev.filter((id) => id !== chatId);
        if (next.length === 0) {
          const fresh = createEmptyChat(activeProject?.root);
          setChats((cs) => [fresh, ...cs]);
          setActiveChatId(fresh.id);
          return [fresh.id];
        }
        if (activeChatId === chatId) {
          const fallbackId = next[next.length - 1];
          setActiveChatId(fallbackId);
          const fallbackChat = chats.find((c) => c.id === fallbackId);
          if (fallbackChat?.projectRoot && fallbackChat.projectRoot !== activeProjectRoot) {
            setActiveProjectRoot(fallbackChat.projectRoot);
          }
        }
        return next;
      });
    },
    [activeChatId, activeProject, activeProjectRoot, chats]
  );

  useEffect(() => {
    void refreshProjectData();
  }, [refreshProjectData]);

  const attachProject = (proj: OpenedProject) => {
    setProjects((prev) => [proj, ...prev.filter((p) => p.root !== proj.root)]);
    setActiveProjectRoot(proj.root);
    if (!dataDir) {
      void getDefaultDataDir().then((dir) => {
        if (dir) {
          setDataDir(dir);
          void fetchDaemonStatus(dir).then(setDaemon);
        }
      });
    }
    const toastId = `proj-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
    const toastTitle = `Opened ${proj.name}`;
    setToasts((prev) => [
      ...prev.filter((t) => t.title !== toastTitle).slice(-2),
      {
        id: toastId,
        kind: "system",
        title: toastTitle,
        text: proj.has_harness
          ? "Connected via shared .harness project contract."
          : "Opened folder (no .harness directory yet).",
      },
    ]);
    setTimeout(() => {
      if (typeof window === "undefined") return;
      setToasts((prev) => prev.filter((t) => t.id !== toastId));
    }, 3500);
  };

  const handleOpenProject = async () => {
    if (isTauriRuntime()) {
      const picked = await pickProjectFolder();
      if (picked) {
        attachProject(picked);
        return;
      }
    }
    setShowOpenModal(true);
  };

  const handleOpenProjectSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = projectPathInput.trim();
    if (!trimmed) return;
    const inspected = await inspectProject(trimmed);
    attachProject(inspected);
    setProjectPathInput("");
    setShowOpenModal(false);
  };

  const handleCloseProject = (root: string) => {
    setProjects((prev) => prev.filter((p) => p.root !== root));
    if (activeProjectRoot === root) {
      setActiveProjectRoot(null);
    }
  };

  const handleNewChat = () => {
    const defProvider = settingsSnapshot?.provider?.provider;
    const defAdapter = defProvider ? providerToAdapterKind(defProvider) : "Antigravity";
    const defModel = settingsSnapshot?.provider?.model || undefined;
    const next = createEmptyChat(activeProject?.root, defAdapter, defModel);
    if (defProvider) next.provider = defProvider;
    setChats((prev) => [next, ...prev]);
    setOpenTabIds((prev) => [...prev, next.id]);
    setActiveChatId(next.id);
    setView("chat");
  };

  const handleDeleteChat = (id: string) => {
    setChats((prev) => {
      const next = prev.filter((c) => c.id !== id);
      if (next.length === 0) {
        const fresh = createEmptyChat(activeProject?.root);
        setActiveChatId(fresh.id);
        setOpenTabIds([fresh.id]);
        return [fresh];
      }
      setOpenTabIds((tabs) => {
        const filtered = tabs.filter((tid) => tid !== id);
        if (filtered.length === 0) {
          setActiveChatId(next[0].id);
          return [next[0].id];
        }
        if (activeChatId === id) {
          setActiveChatId(filtered[filtered.length - 1]);
        }
        return filtered;
      });
      return next;
    });
  };

  // Poll streamed daemon conversation events for owned & shared mirrored chats (CON-247, CON-249).
  const hasStreamActive = chats.some(
    (c) =>
      c.syncMode === "shared" ||
      (c.syncMode === "owned" && (c.running || c.pendingAsk || Boolean(c.sessionId)))
  );
  const anyChatRunning = chats.some((c) => c.running || c.pendingAsk);
  useEffect(() => {
    if (!hasStreamActive || !dataDir) return;
    const root = activeProject?.root || ".";
    let cancelled = false;
    const tick = async () => {
      const res = await chatPollEvents({ data_dir: dataDir, root }, lastEventSeqRef.current);
      if (cancelled || res.events.length === 0) return;
      lastEventSeqRef.current = Math.max(lastEventSeqRef.current, res.last_seq);
      const now = new Date().toTimeString().slice(0, 5);
      setChats((prev) =>
        prev.map((chat) => {
          const relevant = res.events.filter((e) => Number(e.event.tab ?? -1) === chat.tabId);
          if (relevant.length === 0) return chat;
          let updated = { ...chat, messages: [...chat.messages] };
          for (const { event } of relevant) {
            const kind = String(event.kind ?? "");
            if (kind === "user_message") {
              const text = String(event.text ?? "").trim();
              if (text) {
                const optIdx = updated.messages.findIndex(
                  (m) => m.id.startsWith("u-opt-") && m.text.trim() === text
                );
                if (optIdx >= 0) {
                  updated.messages[optIdx] = {
                    ...updated.messages[optIdx],
                    id: `u-live-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
                  };
                } else {
                  updated.messages.push({
                    id: `u-live-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
                    role: "user",
                    time: now,
                    text,
                  });
                }
              }
            } else if (kind === "turn_started") {
              updated.running = true;
              updated.activityPhase = "waiting";
              updated.error = undefined;
              if (typeof event.model === "string" && event.model) {
                updated.model = event.model;
              }
            } else if (kind === "task_state") {
              const to = String(event.to ?? "");
              if (to === "running" || to === "verifying") {
                updated.running = true;
              } else if (to === "done" || to === "failed" || to === "abandoned") {
                updated.running = false;
                updated.activityPhase = "idle";
              }
            } else if (kind === "text" || kind === "text_delta") {
              const chunk = String(event.text ?? "");
              updated.streamingText = (updated.streamingText ?? "") + chunk;
              updated.activityPhase = "typing";
            } else if (kind === "thinking" || kind === "thinking_delta") {
              const chunk = String(event.text ?? "");
              updated.thinkingText = (updated.thinkingText ?? "") + chunk;
              updated.activityPhase = "thinking";
            } else if (kind === "tool_call" || kind === "tool") {
              const name = String(event.name ?? event.tool ?? "tool");
              const callId = String(event.id ?? `tc-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`);
              const summary = String(event.summary ?? "");
              const input = typeof event.input === "string" ? event.input : undefined;
              const mapTab = event.map_tab === "mindmaps" || event.map_tab === "flowcharts" ? event.map_tab : undefined;
              const mapId = typeof event.map_id === "number" ? event.map_id : undefined;
              updated.activeTool = name;
              updated.activityPhase = "tool";
              updated.toolCalls = [...(updated.toolCalls ?? []), name];
              if (!updated.messages.some((m) => m.callId === callId)) {
                updated.messages.push({
                  id: `t-${callId}`,
                  callId,
                  role: "tool",
                  time: now,
                  meta: name,
                  text: summary,
                  input,
                  status: "running",
                  mapTab,
                  mapId,
                });
              }
            } else if (kind === "tool_decision") {
              const callId = String(event.id ?? "");
              const allowed = Boolean(event.allowed);
              const by = String(event.by ?? "");
              const reason = typeof event.reason === "string" ? event.reason : undefined;
              updated.messages = updated.messages.map((m) =>
                m.callId === callId
                  ? {
                      ...m,
                      decidedBy: by || m.decidedBy,
                      status: allowed ? m.status : "denied",
                      output: !allowed && reason ? reason : m.output,
                    }
                  : m
              );
            } else if (kind === "tool_result") {
              const callId = String(event.id ?? "");
              const isErr = Boolean(event.is_error);
              const output = typeof event.output === "string" ? event.output : "";
              updated.messages = updated.messages.map((m) =>
                m.callId === callId
                  ? { ...m, status: isErr ? "error" : "done", output }
                  : m
              );
              updated.activeTool = undefined;
              if (updated.running) updated.activityPhase = "thinking";
            } else if (kind === "hook") {
              updated.messages.push({
                id: `h-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
                role: "hook",
                time: now,
                point: String(event.point ?? ""),
                meta: String(event.hook ?? "hook"),
                outcome: String(event.outcome ?? "reminder"),
                text: String(event.text ?? ""),
              });
            } else if (kind === "inbound") {
              const label = String(event.label ?? "callback");
              const text = String(event.text ?? "");
              if (text.trim()) {
                updated.messages.push({
                  id: `cb-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
                  role: label === "ultimatool" ? "user" : "callback",
                  kind: String(event.inbound_kind ?? "callback"),
                  meta: label,
                  time: now,
                  text,
                });
              }
            } else if (kind === "ask") {
              const call = (event.call as Record<string, unknown>) ?? {};
              const toolName = String(call.name ?? "Approval required");
              const callInput = (call.input as Record<string, unknown>) ?? {};
              const isResearchAsk = /research_exit/i.test(toolName);
              const inputStr = isResearchAsk && typeof callInput.summary === "string" && callInput.summary.trim()
                ? callInput.summary.trim()
                : call.input
                ? JSON.stringify(call.input).slice(0, 220)
                : "";
              updated.pendingAsk = {
                callId: String(call.id ?? `ask-${Date.now()}`),
                toolName,
                summary: inputStr || "Agent requests your approval to proceed.",
              };
            } else if (kind === "research_mode") {
              const on = Boolean(event.on);
              updated.mode = on ? "research" : updated.mode === "research" ? "chat" : updated.mode;
            } else if (kind === "plan_mode") {
              const on = Boolean(event.on);
              updated.mode = on ? "plan" : updated.mode === "plan" ? "chat" : updated.mode;
            } else if (kind === "step_debug") {
              const on = Boolean(event.on);
              updated.mode = on ? "debug" : updated.mode === "debug" ? "chat" : updated.mode;
            } else if (kind === "ask_withdrawn") {
              updated.pendingAsk = undefined;
            } else if (kind === "error") {
              updated.error = String(event.message ?? event.text ?? "Daemon error");
              updated.running = false;
              updated.activityPhase = "idle";
            } else if (kind === "turn_finished" || kind === "done") {
              const finalText = (updated.streamingText ?? "").trim();
              const finalThinking = (updated.thinkingText ?? "").trim();
              if (finalText || finalThinking) {
                updated.messages.push({
                  id: `a-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
                  role: "assistant",
                  time: now,
                  text: finalText,
                  thinking: finalThinking || undefined,
                });
              }
              if (event.usage && typeof event.usage === "object") {
                updated.lastUsage = event.usage as ChatSession["lastUsage"];
              }
              updated.streamingText = undefined;
              updated.thinkingText = undefined;
              updated.toolCalls = undefined;
              updated.activeTool = undefined;
              // Keep `updated.pendingAsk` pinned until explicitly answered or `ask_withdrawn`
              // (plan/protocol approval cards remain open after a planning turn finishes).
              updated.running = false;
              updated.activityPhase = "idle";
            }
          }
          return updated;
        })
      );
    };
    const timer = setInterval(() => void tick(), anyChatRunning ? 200 : 450);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [hasStreamActive, anyChatRunning, activeProject, dataDir]);

  // Tail disk JSONL only for fallback `live_elsewhere` sessions on older daemons (CON-247).
  // CON-249 `shared` sessions stream directly via `chatPollEvents` above.
  const activeChatObj = chats.find((c) => c.id === activeChatId);
  const shouldTailActive = Boolean(
    activeProject &&
      dataDir &&
      activeChatObj?.sessionId &&
      activeChatObj.syncMode === "live_elsewhere"
  );
  const activeRunning = Boolean(activeChatObj?.running);
  useEffect(() => {
    if (!shouldTailActive || !activeProject || !dataDir || !activeChatObj?.sessionId) return;
    const sessionId = activeChatObj.sessionId;
    const chatId = activeChatObj.id;
    let cancelled = false;
    const pollTranscript = async () => {
      const loaded = await fetchProjectSessionMessages(
        { data_dir: dataDir, root: activeProject.root },
        sessionId,
        150
      );
      if (cancelled) return;
      setChats((prev) =>
        prev.map((c) => {
          if (c.id !== chatId) return c;
          const merged = mergeWithOptimistic(loaded.messages, c.messages);
          const act = loaded.activity;
          return {
            ...c,
            messages: merged,
            loaded: true,
            running: act.running,
            activityPhase: act.phase,
            activeTool: act.active_tool ?? undefined,
            thinkingText: act.live_thinking ?? undefined,
            streamingText: act.live_text ?? undefined,
            lastUsage: act.usage ?? c.lastUsage,
          };
        })
      );
    };
    const intervalMs = activeRunning ? 600 : 1500;
    const timer = setInterval(() => void pollTranscript(), intervalMs);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [shouldTailActive, activeRunning, activeProject, dataDir, activeChatObj?.sessionId, activeChatObj?.id]);

  const pushToast = useCallback((kind: ToastItem["kind"], title: string, text: string) => {
    const tid = `toast-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`;
    setToasts((prev) => [{ id: tid, kind, title, text }, ...prev.slice(0, 4)]);
    setTimeout(() => setToasts((prev) => prev.filter((t) => t.id !== tid)), 3000);
  }, []);

  const appendSystemCard = useCallback((chatId: string, label: string, text: string) => {
    const now = new Date().toTimeString().slice(0, 5);
    setChats((prev) =>
      prev.map((c) =>
        c.id === chatId
          ? {
              ...c,
              messages: [
                ...c.messages,
                {
                  id: `sys-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
                  role: "system",
                  time: now,
                  meta: label,
                  text,
                },
              ],
            }
          : c
      )
    );
  }, []);

  const handleTogglePlanMode = useCallback(
    async (chatId: string) => {
      const target = chats.find((c) => c.id === chatId);
      if (!target) return;
      const nextOn = target.mode !== "plan";
      setChats((prev) =>
        prev.map((c) => (c.id === chatId ? { ...c, mode: nextOn ? "plan" : "chat" } : c))
      );
      if (dataDir) {
        const root = target.projectRoot || activeProject?.root || ".";
        await sendSessionControl(
          { data_dir: dataDir, root, session_id: target.sessionId },
          target.tabId,
          "plan",
          { on: nextOn }
        );
      }
      pushToast("callback", "Plan Mode", nextOn ? "Planning Pipeline enabled" : "Planning Pipeline disabled");
    },
    [chats, dataDir, activeProject?.root, pushToast]
  );

  const handleStopMonitor = useCallback(
    async (id: string) => {
      if (!dataDir) return;
      const ok = await stopMonitor(dataDir, id);
      pushToast("callback", "Monitor", ok ? `Stopped monitor ${id}` : `Failed to stop monitor ${id}`);
      if (ok && activeProject) {
        const snap = await fetchSettingsSnapshot({ data_dir: dataDir, root: activeProject.root });
        if (snap) setSettingsSnapshot(snap);
      }
    },
    [dataDir, activeProject, pushToast]
  );

  const handleUnqueueLast = useCallback(
    (chatId: string): string | null => {
      const target = chats.find((c) => c.id === chatId);
      if (!target) return null;
      const lastOptIdx = [...target.messages]
        .map((m, idx) => ({ m, idx }))
        .reverse()
        .find(({ m }) => m.role === "user" && m.id.startsWith("u-opt-"));
      if (!lastOptIdx) return null;
      const text = lastOptIdx.m.text;
      setChats((prev) =>
        prev.map((c) =>
          c.id === chatId
            ? { ...c, messages: c.messages.filter((_, idx) => idx !== lastOptIdx.idx) }
            : c
        )
      );
      return text;
    },
    [chats]
  );

  const handleSlashCommand = async (chatId: string, rawText: string): Promise<boolean> => {
    const trimmed = rawText.trim();
    if (!trimmed.startsWith("/")) return false;
    const [cmdRaw, ...restParts] = trimmed.split(/\s+/);
    const cmd = cmdRaw.toLowerCase();
    const arg = restParts.join(" ").trim();
    const target = chats.find((c) => c.id === chatId);
    if (!target) return false;
    const root = target.projectRoot || activeProject?.root || ".";
    const ctx = { data_dir: dataDir, root, session_id: target.sessionId };

    if (cmd === "/clear") {
      setChats((prev) => prev.map((c) => (c.id === chatId ? { ...c, messages: [], error: undefined } : c)));
      pushToast("callback", "Transcript Cleared", "Visible transcript cleared.");
      return true;
    }
    if (cmd === "/settings") {
      setView("settings");
      return true;
    }
    if (cmd === "/dashboard") {
      setView("updates");
      return true;
    }
    if (cmd === "/research") {
      const on = arg.toLowerCase() !== "off";
      setChats((prev) => prev.map((c) => (c.id === chatId ? { ...c, mode: on ? "research" : "chat" } : c)));
      if (dataDir) {
        await sendSessionControl(ctx, target.tabId, "research", { on });
      }
      appendSystemCard(
        chatId,
        "Research Pipeline",
        on
          ? "Research Pipeline enabled (STRICT RESEARCH-ONLY — findings are auto-tagged `research`)."
          : "Research Pipeline disabled."
      );
      return true;
    }
    if (cmd === "/plan") {
      const on = arg.toLowerCase() !== "off";
      setChats((prev) => prev.map((c) => (c.id === chatId ? { ...c, mode: on ? "plan" : "chat" } : c)));
      if (dataDir) {
        await sendSessionControl(ctx, target.tabId, "plan", { on });
      }
      appendSystemCard(chatId, "PLAN", on ? "Planning Pipeline enabled (`/plan`)." : "Planning Pipeline disabled (`/plan off`).");
      return true;
    }
    if (cmd === "/stepdebug") {
      const on = arg.toLowerCase() !== "off";
      if (dataDir) {
        await sendSessionControl(ctx, target.tabId, "stepdebug", { on });
      }
      appendSystemCard(chatId, "STEPDEBUG", on ? "Step-debug mode enabled." : "Step-debug mode disabled.");
      return true;
    }
    if (cmd === "/nick") {
      if (!arg) {
        appendSystemCard(chatId, "NICK", "Usage: `/nick <name>`");
        return true;
      }
      setChats((prev) => prev.map((c) => (c.id === chatId ? { ...c, nick: arg } : c)));
      if (dataDir) {
        await sendSessionControl(ctx, target.tabId, "nick", { name: arg });
      }
      appendSystemCard(chatId, "NICK", `Session nick set to \`${arg}\`.`);
      return true;
    }
    if (cmd === "/protocols") {
      const list = settingsSnapshot?.behaviour?.protocols ?? [];
      const body =
        list.length === 0
          ? "No custom protocols discovered in this project."
          : list.map((p) => `- **${p.name}**${p.source ? ` (${p.source})` : ""}${p.summary ? `: ${p.summary}` : ""}`).join("\n");
      appendSystemCard(chatId, "PROTOCOLS", body);
      return true;
    }
    if (cmd === "/protocol") {
      if (!arg) {
        appendSystemCard(chatId, "PROTOCOL", "Usage: `/protocol <name|file|link>` or `/protocol off`");
        return true;
      }
      const off = arg.toLowerCase() === "off";
      if (dataDir) {
        await sendSessionControl(ctx, target.tabId, "protocol", off ? { off: true } : { name: arg });
      }
      appendSystemCard(chatId, "PROTOCOL", off ? "Stopped active protocol." : `Proposed protocol \`${arg}\`.`);
      return true;
    }
    if (cmd === "/skills") {
      const skills = dataDir ? await fetchSkillsList(ctx) : [];
      const body =
        skills.length === 0
          ? "No harness skills found in `.harness/skills` or `~/.harness/skills`."
          : skills.map((s) => `- **${s.name}** (${s.scope})${s.description ? `: ${s.description}` : ""}`).join("\n");
      appendSystemCard(chatId, "SKILLS", body);
      return true;
    }
    if (cmd === "/monitors") {
      if (restParts[0]?.toLowerCase() === "stop" && restParts[1]) {
        await handleStopMonitor(restParts[1]);
        appendSystemCard(chatId, "MONITORS", `Stop requested for monitor \`${restParts[1]}\`.`);
        return true;
      }
      const mons = settingsSnapshot?.pipelines?.monitors ?? [];
      const body =
        mons.length === 0
          ? "No active daemon-hosted monitors."
          : mons.map((m) => `- \`${m.id}\` **${m.name || m.id}** (${m.status || "running"})${m.description ? ` — ${m.description}` : ""}`).join("\n");
      appendSystemCard(chatId, "MONITORS", body);
      return true;
    }
    if (cmd === "/init") {
      if (!dataDir) {
        appendSystemCard(chatId, "INIT", "Open a project folder to initialize `.harness/` and `docs/`.");
        return true;
      }
      const res = await initProjectScaffold(ctx);
      appendSystemCard(
        chatId,
        "INIT",
        res.ok
          ? res.created.length > 0
            ? `Created: ${res.created.map((d) => `\`${d}\``).join(", ")}`
            : "`.harness/` and `docs/` already exist (nothing overwritten)."
          : `Init failed: ${res.error ?? "unknown error"}`
      );
      return true;
    }
    if (cmd === "/zen") {
      const next = arg.toLowerCase() === "off" ? false : !zenMode;
      setZenMode(next);
      if (next) setView("chat");
      void setWindowFullscreen(next);
      return true;
    }
    if (cmd === "/orchestrate") {
      const next = arg.toLowerCase() === "off" ? false : !orchestrating;
      setOrchestrating(next);
      if (dataDir) {
        await orchestraToggle(ctx, target.tabId, next);
      }
      appendSystemCard(
        chatId,
        "ORCHESTRA",
        next
          ? "Orchestration mode enabled (`/orchestrate`). Use `+ Spawn` or `/spawn` to launch slave windows."
          : "Orchestration mode disabled (`/orchestrate off`)."
      );
      return true;
    }
    if (cmd === "/spawn") {
      setSpawnModalOpen(true);
      return true;
    }
    if (cmd === "/rooms") {
      void handleOpenRooms();
      return true;
    }
    if (cmd === "/exit" || cmd === "/quit") {
      const remembered = settingsSnapshot?.behaviour?.on_exit;
      if (remembered && remembered !== "ask") {
        if (dataDir) {
          void leaveSession(ctx, target.tabId, remembered, false);
        }
        handleCloseTab(chatId);
      } else {
        setLeaveModalChatId(chatId);
      }
      return true;
    }
    return false;
  };

  const handleSendMessage = async (chatId: string, text: string, attachments: AttachmentItem[] = []) => {
    if (attachments.length === 0 && text.trim().startsWith("/")) {
      const handled = await handleSlashCommand(chatId, text);
      if (handled) return;
    }
    const target = chats.find((c) => c.id === chatId);
    if (!target) return;
    const now = new Date().toTimeString().slice(0, 5);
    const optimisticId = `u-opt-${Date.now()}`;
    const displayText = text.trim() || (attachments.length > 0 ? attachments.map((a) => a.name).join(", ") : "");
    setChats((prev) =>
      prev.map((c) => {
        if (c.id !== chatId) return c;
        const title = c.messages.length === 0 && !c.sessionId ? displayText.slice(0, 48) : c.title;
        return {
          ...c,
          title,
          running: true,
          error: undefined,
          streamingText: "",
          messages: [
            ...c.messages,
            {
              id: optimisticId,
              role: "user",
              time: now,
              text: displayText,
              attachments: attachments.length > 0 ? attachments : undefined,
            },
          ],
        };
      })
    );

    if (!dataDir) {
      setChats((prev) =>
        prev.map((c) =>
          c.id === chatId
            ? { ...c, running: false, streamingText: undefined, error: "Connect to multitool-daemon to send live messages." }
            : c
        )
      );
      return;
    }

    const root = target.projectRoot || activeProject?.root || ".";
    const res = await chatSend(
      { data_dir: dataDir, root, session_id: target.sessionId },
      {
        tab_id: target.tabId,
        session_id: target.sessionId,
        text,
        adapter: target.provider || target.adapter,
        model: target.model,
        attachments: attachments.map((a) => a.path),
      }
    );

    if (!res.ok) {
      setChats((prev) =>
        prev.map((c) =>
          c.id === chatId
            ? { ...c, running: false, streamingText: undefined, error: res.error || "Failed to send message to daemon." }
            : c
        )
      );
      return;
    }

    setChats((prev) =>
      prev.map((c) =>
        c.id === chatId
          ? {
              ...c,
              sessionId: res.session_id ?? c.sessionId,
              syncMode: res.mode ?? "owned",
              live: true,
              running: true,
              error: undefined,
            }
          : c
      )
    );
  };

  const handleStopChat = async (chatId: string) => {
    const target = chats.find((c) => c.id === chatId);
    if (!target || !dataDir) return;
    const root = target.projectRoot || activeProject?.root || ".";
    await chatStop({ data_dir: dataDir, root }, target.tabId);
    setChats((prev) =>
      prev.map((c) => (c.id === chatId ? { ...c, running: false, streamingText: undefined, thinkingText: undefined } : c))
    );
  };

  const handleAnswerAsk = async (chatId: string, answer: "once" | "always" | "deny") => {
    const target = chats.find((c) => c.id === chatId);
    if (!target || !dataDir) return;
    const root = target.projectRoot || activeProject?.root || ".";
    await chatAnswer({ data_dir: dataDir, root }, target.tabId, answer);
    setChats((prev) =>
      prev.map((c) => (c.id === chatId ? { ...c, pendingAsk: undefined } : c))
    );
  };

  const handleRenameChat = (chatId: string, newTitle: string) => {
    const trimmed = newTitle.trim();
    if (!trimmed) return;
    const map = loadStringMap(RENAMED_CHATS_KEY);
    map[chatId] = trimmed;
    try {
      localStorage.setItem(RENAMED_CHATS_KEY, JSON.stringify(map));
    } catch {
      // ignore
    }
    setChats((prev) => prev.map((c) => (c.id === chatId ? { ...c, title: trimmed } : c)));
  };

  const handleTogglePinChat = (chatId: string) => {
    const set = loadStringSet(PINNED_CHATS_KEY);
    if (set.has(chatId)) set.delete(chatId);
    else set.add(chatId);
    try {
      localStorage.setItem(PINNED_CHATS_KEY, JSON.stringify(Array.from(set)));
    } catch {
      // ignore
    }
    setChats((prev) => prev.map((c) => (c.id === chatId ? { ...c, pinned: set.has(chatId) } : c)));
  };

  const handleRetryLastMessage = (chatId: string) => {
    const target = chats.find((c) => c.id === chatId);
    if (!target) return;
    const lastUser = [...target.messages].reverse().find((m) => m.role === "user");
    if (lastUser?.text) {
      void handleSendMessage(chatId, lastUser.text);
    }
  };

  const handleAdapterChange = (chatId: string, adapter: AdapterKind, provider?: string, model?: string) => {
    setChats((prev) =>
      prev.map((c) =>
        c.id !== chatId
          ? c
          : { ...c, adapter, provider, model: model || ADAPTER_MODELS[adapter] }
      )
    );
  };

  const handleCreateHook = async (hook: MessageHookItem) => {
    if (activeProject && dataDir) {
      await createHookBridge({ data_dir: dataDir, root: activeProject.root }, hook);
    }
    setHooks((prev) => [...prev.filter((h) => !(h.name === hook.name && h.scope === hook.scope)), hook]);
  };

  const handleDeleteHook = async (name: string, scope: HookScope) => {
    if (activeProject && dataDir) {
      await deleteHookBridge({ data_dir: dataDir, root: activeProject.root }, name, scope);
    }
    setHooks((prev) => prev.filter((h) => !(h.name === name && h.scope === scope)));
  };

  // Lazily mount the live dashboard iframe on first dashboard tab click, OR pre-warm it after
  // idle so clicking Updates / Journal / Flowcharts opens instantaneously (journal#2956).
  useEffect(() => {
    if (!activeProject || !dashboardUrl || dashboardMounted) return;
    if (!isTauriRuntime()) return;
    const timer = setTimeout(() => {
      setDashboardMounted(true);
    }, 1200);
    return () => clearTimeout(timer);
  }, [activeProject, dashboardUrl, dashboardMounted]);

  const handleFocusDashboard = (kind: DashboardFocusKind, id: number, nodeId?: number) => {
    const targetTab: DashboardTab =
      kind === "journal" ? "journal" : kind === "mindmap" ? "mindmaps" : kind === "flowchart" ? "flowcharts" : "updates";
    pendingFocusRef.current = { kind, id, nodeId };
    if (!dashboardMounted) {
      setInitialDashTab(targetTab);
      setDashboardMounted(true);
    }
    setView(targetTab);
    const win = dashFrameRef.current?.contentWindow;
    if (win) {
      win.postMessage({ type: "ultimatool:focus", kind, id, nodeId }, "*");
      pendingFocusRef.current = null;
    }
  };

  const handleInsertRef = (refText: string) => {
    setView("chat");
    window.dispatchEvent(new CustomEvent("ultimatool:insert-ref", { detail: { text: refText } }));
  };

  useEffect(() => {
    if (isDashboardTab(view) && !dashboardMounted) {
      setInitialDashTab(view);
      setDashboardMounted(true);
    }
    const win = dashFrameRef.current?.contentWindow;
    if (!win) return;
    const visible = isDashboardTab(view);
    win.postMessage({ type: "ultimatool:visible", visible }, "*");
    if (visible) {
      win.postMessage({ type: "ultimatool:tab", tab: view }, "*");
    }
  }, [view, dashboardMounted]);

  useEffect(() => {
    const win = dashFrameRef.current?.contentWindow;
    if (!win) return;
    win.postMessage({ type: "ultimatool:theme", theme: resolved }, "*");
  }, [resolved]);

  // Auto-spawn / auto-close native Tauri slave windows when subagents appear or exit (journal#2989).
  useEffect(() => {
    if (!activeProject) return;
    const liveNicks = new Set(subagents.map((s) => s.nick));
    for (const sa of subagents) {
      if (!spawnedSlaveWindowsRef.current.has(sa.nick)) {
        spawnedSlaveWindowsRef.current.add(sa.nick);
        void spawnSlaveWindow({
          nick: sa.nick,
          sessionId: sa.session_id,
          projectRoot: activeProject.root,
          adapter: sa.adapter,
          model: sa.model,
          taskId: sa.task ?? null,
        });
      }
    }
    for (const prevNick of Array.from(spawnedSlaveWindowsRef.current)) {
      if (!liveNicks.has(prevNick)) {
        spawnedSlaveWindowsRef.current.delete(prevNick);
        void closeSlaveWindow(prevNick);
      }
    }
  }, [subagents, activeProject]);

  // Poll live orchestra subagents every 2.5s while orchestrating or when any chat is running.
  useEffect(() => {
    if (!dataDir || !activeProject) return;
    const anyRunning = chats.some((c) => c.running);
    if (!orchestrating && !anyRunning && subagents.length === 0) return;
    const ctx = { data_dir: dataDir, root: activeProject.root };
    const timer = setInterval(() => {
      void fetchOrchestraState(ctx).then((st) => {
        setOrchestrating(st.orchestrating);
        setSubagents(st.subagents);
      });
    }, 2500);
    return () => clearInterval(timer);
  }, [dataDir, activeProject, orchestrating, chats, subagents.length]);

  // Global ⌘K / Ctrl+K shortcut for Command Palette (CON-248) & F11 / Ctrl+Shift+Z / Esc for Zen Mode (journal#2957)
  const toggleZenMode = useCallback((explicit?: boolean) => {
    setZenMode((prev) => {
      const next = explicit !== undefined ? explicit : !prev;
      if (next) setView("chat");
      void setWindowFullscreen(next);
      return next;
    });
  }, []);

  const handleOpenRooms = useCallback(async () => {
    setRoomsOpen(true);
    if (!dataDir) return;
    const root = activeProject?.root || ".";
    const list = await fetchRoomsList({ data_dir: dataDir, root });
    setRooms(list);
    if (list[0]) {
      setActiveRoomId(list[0].id);
      const msgs = await readRoom({ data_dir: dataDir, root }, list[0].id);
      setRoomMessages(msgs);
    }
  }, [dataDir, activeProject?.root]);

  const handleOpenChatEdit = useCallback(
    async (chatId: string) => {
      const target = chats.find((c) => c.id === chatId);
      if (!target?.sessionId || !dataDir) return;
      const root = target.projectRoot || activeProject?.root || ".";
      const cards = await fetchChatEditCards({ data_dir: dataDir, root }, target.sessionId);
      setChatEditState({ sessionId: target.sessionId, title: target.title, cards });
    },
    [chats, dataDir, activeProject?.root]
  );

  const handleDumpZip = useCallback(
    async (chatId: string) => {
      const target = chats.find((c) => c.id === chatId);
      if (!target?.sessionId || !dataDir) return;
      const root = target.projectRoot || activeProject?.root || ".";
      const res = await chatDumpZip({ data_dir: dataDir, root }, target.sessionId);
      pushToast("callback", "Export .zip", res.ok ? `Saved ${res.path}` : "Export failed");
    },
    [chats, dataDir, activeProject?.root, pushToast]
  );

  const handleImportZip = useCallback(async () => {
    if (!dataDir || !activeProject) return;
    const picked = await pickChatZip();
    if (!picked) return;
    const res = await chatLoadZip({ data_dir: dataDir, root: activeProject.root }, picked);
    pushToast("callback", "Import .zip", res.ok ? `Imported ${res.title || res.session_id}` : "Import failed");
    if (res.ok) void refreshProjectData();
  }, [dataDir, activeProject, pushToast, refreshProjectData]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((prev) => !prev);
      } else if (e.key === "F11" || ((e.metaKey || e.ctrlKey) && e.shiftKey && e.key.toLowerCase() === "z")) {
        e.preventDefault();
        toggleZenMode();
      } else if (e.key === "Escape" && zenMode) {
        e.preventDefault();
        toggleZenMode(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [toggleZenMode, zenMode]);

  // Live UI Debug Bridge (CON-248): exposes `window.__ULTIMATOOL_DEBUG__` for CLI visual QA and
  // optionally polls `/debug/ui/report` when debug mode is enabled via `?debug=1` or storage.
  const applyDebugCommand = useCallback(
    (cmd: Record<string, unknown>) => {
      const action = String(cmd.action ?? "");
      if (typeof cmd.theme === "string" && (cmd.theme === "dark" || cmd.theme === "light" || cmd.theme === "system")) {
        setPreference(cmd.theme);
      }
      if (action === "set_theme" && typeof cmd.value === "string" && (cmd.value === "dark" || cmd.value === "light" || cmd.value === "system")) {
        setPreference(cmd.value);
      }
      const nextTab = (cmd.tab ?? cmd.activeTab ?? cmd.view) as string | undefined;
      if (
        nextTab &&
        (nextTab === "chat" || nextTab === "settings" || isDashboardTab(nextTab as AppView))
      ) {
        setView(nextTab as AppView);
      }
      const nextSec = (cmd.settingsSection ?? cmd.section) as string | undefined;
      if (nextSec && (SETTINGS_SECTIONS as readonly string[]).includes(nextSec)) {
        setSettingsSection(nextSec as SettingsSection);
        if (!nextTab) setView("settings");
      }
      if (action === "open_settings") {
        setView("settings");
      }
      if (action === "toggle_command_palette" || typeof cmd.commandPaletteOpen === "boolean") {
        setPaletteOpen((prev) =>
          typeof cmd.commandPaletteOpen === "boolean" ? cmd.commandPaletteOpen : !prev
        );
      }
      if (typeof cmd.chatId === "string" && cmd.chatId) {
        void handleSelectChat(cmd.chatId);
      }
      if (typeof cmd.projectRoot === "string" && cmd.projectRoot) {
        void inspectProject(cmd.projectRoot).then((proj) => attachProject(proj));
      }
    },
    [setPreference, handleSelectChat]
  );

  useEffect(() => {
    const win = window as unknown as Record<string, unknown>;
    win.__ULTIMATOOL_DEBUG__ = {
      getState: () => ({
        theme: resolved,
        active_tab: view,
        project_root: activeProject?.root ?? null,
        active_session_id: activeChatObj?.sessionId ?? null,
        settings_section: settingsSection,
        command_palette_open: paletteOpen,
      }),
      apply: (cmd: Record<string, unknown>) => applyDebugCommand(cmd),
    };
    return () => {
      delete win.__ULTIMATOOL_DEBUG__;
    };
  }, [resolved, view, activeProject?.root, activeChatObj?.sessionId, settingsSection, paletteOpen, applyDebugCommand]);

  useEffect(() => {
    const params = new URLSearchParams(window.location.search);
    const debugEnabled = params.get("debug") === "1" || Boolean(localStorage.getItem("ultimatool-debug-url"));
    if (!debugEnabled) return;
    const baseUrl = params.get("debug_url") || localStorage.getItem("ultimatool-debug-url") || "http://127.0.0.1:40729";
    const token = params.get("debug_token") || localStorage.getItem("ultimatool-debug-token") || "dev-debug-token";
    let ackSeq = 0;
    let alive = true;
    const sync = async () => {
      try {
        const res = await fetch(`${baseUrl}/debug/ui/report`, {
          method: "POST",
          headers: {
            "Content-Type": "application/json",
            Authorization: `Bearer ${token}`,
          },
          body: JSON.stringify({
            theme: resolved,
            active_tab: view,
            project_root: activeProject?.root ?? null,
            active_session_id: activeChatObj?.sessionId ?? null,
            settings_section: settingsSection,
            command_palette_open: paletteOpen,
            ack_seq: ackSeq,
          }),
        });
        if (!alive || !res.ok) return;
        const data = (await res.json()) as { pending_commands?: Array<Record<string, unknown>> };
        for (const cmd of data.pending_commands ?? []) {
          applyDebugCommand(cmd);
          const seq = Number(cmd.seq ?? 0);
          if (seq > ackSeq) ackSeq = seq;
        }
      } catch {
        // debug router offline
      }
    };
    const timer = setInterval(() => void sync(), 800);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [resolved, view, activeProject?.root, activeChatObj?.sessionId, settingsSection, paletteOpen, applyDebugCommand]);

  const activeDashboardMeta = DASHBOARD_TABS.find((t) => t.id === view);
  const embeddedDashboardSrc = dashboardUrl
    ? `${dashboardUrl}${dashboardUrl.includes("?") ? "&" : "?"}embed=shell&tab=${initialDashTab}&theme=${resolved}`
    : null;

  return (
    <div className="app-shell" data-zen={zenMode ? "true" : "false"}>
      {zenMode && (
        <button
          type="button"
          className="zen-exit-chip"
          data-testid="zen-exit-btn"
          aria-label="Exit Zen Mode"
          onClick={() => toggleZenMode(false)}
          style={{
            position: "fixed",
            bottom: 16,
            right: 18,
            zIndex: 90,
            padding: "4px 10px",
            fontSize: 11,
            opacity: 0.35,
          }}
        >
          Exit Zen (Esc / F11)
        </button>
      )}
      {/* Ultra-slim 44px AGY v2 Titlebar (hidden in Zen Mode) */}
      {!zenMode && (
      <header className="titlebar">
        <div className="titlebar-group">
          <UltimatoolLogo size={22} />
          <strong style={{ letterSpacing: "-0.015em", fontSize: 13.5 }}>Harness Ultimatool</strong>
          <span className="v2-badge">v2</span>
          {activeProject && (
            <span className="pill" style={{ maxWidth: 200, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
              <FolderOpen size={11} /> {activeProject.name}
            </span>
          )}
        </div>

        <button
          type="button"
          className="cmd-trigger"
          aria-label="Open Command Palette"
          onClick={() => setPaletteOpen(true)}
        >
          <span style={{ display: "inline-flex", alignItems: "center", gap: 7 }}>
            <Search size={12.5} />
            <span>Search graph, journal, maps, chats…</span>
          </span>
          <span className="kbd-hint">⌘K</span>
        </button>

        <div className="titlebar-group titlebar-right">
          <span className="status-pill">
            <span className={`status-dot ${daemon.connected ? "connected" : ""}`} />
            <span>{daemon.connected ? "Connected" : "Standalone"}</span>
          </span>
          <button
            type="button"
            aria-label="Switch theme"
            onClick={cycleTheme}
            title={`Theme: ${preference} (${resolved})`}
            style={{ padding: "4px 9px" }}
          >
            {preference === "system" ? <Monitor size={13} /> : resolved === "dark" ? <Moon size={13} /> : <Sun size={13} />}
            <span style={{ textTransform: "capitalize" }}>{preference}</span>
          </button>
        </div>
      </header>
      )}

      <div className="main-area">
        {/* Single 48px Far-Left Icon Rail (hidden in Zen Mode) */}
        {!zenMode && (
        <nav className="rail" aria-label="Primary navigation">
          <button
            type="button"
            aria-label="Chat"
            className={view === "chat" ? "active" : ""}
            onClick={() => setView("chat")}
            title="Chat"
          >
            <MessageSquare size={17} />
          </button>

          <div className="rail-divider" />

          {DASHBOARD_TABS.map(({ id, label, description, Icon }) => (
            <button
              key={id}
              type="button"
              aria-label={label}
              className={view === id ? "active" : ""}
              onClick={() => setView(id)}
              title={`${label} — ${description}`}
            >
              <Icon size={17} />
            </button>
          ))}

          <button
            type="button"
            aria-label="Settings"
            className={view === "settings" ? "active" : ""}
            onClick={() => setView("settings")}
            title="Settings"
            style={{ marginTop: "auto" }}
          >
            <Settings size={17} />
          </button>
        </nav>
        )}

        <div
          style={{
            flex: 1,
            display: view === "chat" ? "flex" : "none",
            minWidth: 0,
            minHeight: 0,
            overflow: "hidden",
          }}
        >
          <Workspace
            dataDir={dataDir}
            chats={chats}
            openTabIds={openTabIds}
            activeChatId={activeChatId}
            projects={projects}
            activeProject={activeProject}
            authorizedAdapters={authorizedAdapters}
            hooks={hooks}
            journal={journal}
            verifierGate={verifierGate}
            monitors={settingsSnapshot?.pipelines?.monitors ?? []}
            onSelectChat={(id) => void handleSelectChat(id)}
            onCloseTab={handleCloseTab}
            onNewChat={handleNewChat}
            onDeleteChat={handleDeleteChat}
            onRenameChat={handleRenameChat}
            onTogglePinChat={handleTogglePinChat}
            onOpenProject={handleOpenProject}
            onSelectProject={setActiveProjectRoot}
            onCloseProject={handleCloseProject}
            onSendMessage={(id, text, atts) => void handleSendMessage(id, text, atts)}
            onRetryLastMessage={handleRetryLastMessage}
            onStopChat={(id) => void handleStopChat(id)}
            onAnswerAsk={(id, ans) => void handleAnswerAsk(id, ans)}
            onAdapterChange={handleAdapterChange}
            onOpenDashboardTab={(tab) => setView(tab)}
            onTogglePlanMode={(id) => void handleTogglePlanMode(id)}
            onStopMonitor={(id) => void handleStopMonitor(id)}
            onUnqueueLast={handleUnqueueLast}
            zenMode={zenMode}
            onToggleZenMode={() => toggleZenMode()}
            onUpdateMessage={(chatId, msgId, newText) => {
              const targetChat = chats.find((c) => c.id === chatId);
              const msgIdx = targetChat
                ? targetChat.messages.filter((m) => m.role !== "hook" && m.kind !== "turn_prompt").findIndex((m) => m.id === msgId)
                : -1;
              setChats((prev) =>
                prev.map((c) =>
                  c.id === chatId
                    ? {
                        ...c,
                        messages: c.messages.map((m) =>
                          m.id === msgId
                            ? m.role === "tool"
                              ? { ...m, output: newText, text: newText }
                              : { ...m, text: newText }
                            : m
                        ),
                      }
                    : c
                )
              );
              if (targetChat?.sessionId && dataDir && msgIdx >= 0) {
                const root = targetChat.projectRoot || activeProject?.root || ".";
                void saveChatEdit({ data_dir: dataDir, root }, targetChat.sessionId, targetChat.title, [], { [msgIdx]: newText });
              }
            }}
            onDeleteMessage={(chatId, msgId) => {
              const targetChat = chats.find((c) => c.id === chatId);
              const msgIdx = targetChat
                ? targetChat.messages.filter((m) => m.role !== "hook" && m.kind !== "turn_prompt").findIndex((m) => m.id === msgId)
                : -1;
              setChats((prev) =>
                prev.map((c) =>
                  c.id === chatId
                    ? { ...c, messages: c.messages.filter((m) => m.id !== msgId) }
                    : c
                )
              );
              if (targetChat?.sessionId && dataDir && msgIdx >= 0) {
                const root = targetChat.projectRoot || activeProject?.root || ".";
                void saveChatEdit({ data_dir: dataDir, root }, targetChat.sessionId, targetChat.title, [msgIdx]);
              }
            }}
            onOpenChatEdit={(id) => void handleOpenChatEdit(id)}
            onDumpZip={(id) => void handleDumpZip(id)}
            onOpenRooms={() => void handleOpenRooms()}
            onTranscribeVoice={async (audioB64, mimeType) => {
              if (!dataDir) return null;
              const root = activeProject?.root || ".";
              const res = await transcribeVoiceAudio({ data_dir: dataDir, root }, audioB64, mimeType);
              if (!res.ok) {
                pushToast("callback", "Voice STT", res.error || "Transcription failed");
                return null;
              }
              return res.text ?? null;
            }}
            subagents={subagents}
            orchestrating={orchestrating}
            onToggleOrchestrate={() => {
              const target = chats.find((c) => c.id === activeChatId);
              const next = !orchestrating;
              setOrchestrating(next);
              if (dataDir && target) {
                const root = target.projectRoot || activeProject?.root || ".";
                void orchestraToggle({ data_dir: dataDir, root, session_id: target.sessionId }, target.tabId, next);
              }
              pushToast("callback", "Orchestra", next ? "Orchestration mode ON" : "Orchestration mode OFF");
            }}
            onOpenSpawnSlave={() => setSpawnModalOpen(true)}
            onFocusSlaveWindow={(sa) => {
              const root = activeProject?.root || ".";
              void spawnSlaveWindow({
                nick: sa.nick,
                sessionId: sa.session_id,
                projectRoot: root,
                adapter: sa.adapter,
                model: sa.model,
                taskId: sa.task ?? null,
              });
            }}
            onOpenSlaveLog={(nick) => {
              const target = chats.find((c) => c.id === activeChatId);
              setSlaveLogState({ nick, log: "", loading: true });
              if (!dataDir) {
                setSlaveLogState({ nick, log: "Daemon unavailable.", loading: false });
                return;
              }
              const root = target?.projectRoot || activeProject?.root || ".";
              void orchestraReadSlave({ data_dir: dataDir, root, session_id: target?.sessionId }, target?.tabId ?? 1, nick).then((log) => {
                setSlaveLogState({ nick, log, loading: false });
              });
            }}
            onCloseSlave={(nick) => {
              const target = chats.find((c) => c.id === activeChatId);
              const root = target?.projectRoot || activeProject?.root || ".";
              if (dataDir) {
                void orchestraCloseSlave({ data_dir: dataDir, root, session_id: target?.sessionId }, target?.tabId ?? 1, nick);
              }
              void closeSlaveWindow(nick);
              spawnedSlaveWindowsRef.current.delete(nick);
              setSubagents((prev) => prev.filter((s) => s.nick !== nick));
              setSlaveLogState((prev) => (prev?.nick === nick ? null : prev));
              pushToast("callback", "Slave Closed", `Closed slave @${nick}`);
            }}
            onAnswerSubagentPermission={(nick, answer) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void answerOrchestraPermission({ data_dir: dataDir, root }, nick, answer).then(() => {
                setSubagents((prev) =>
                  prev.map((s) => (s.nick === nick ? { ...s, pending_permission: null } : s))
                );
                pushToast("callback", "Subagent Permission", `${answer} → @${nick}`);
              });
            }}
          />
        </div>

        {/* Lazy-Mounted Persistent Live Multitool Dashboard (all 6 tabs: Updates 3D Graph, Journal, Mind maps, Flowcharts, Games, Agents) */}
        {activeProject && embeddedDashboardSrc && dashboardMounted && (
          <main
            style={{
              flex: 1,
              display: isDashboardTab(view) ? "flex" : "none",
              flexDirection: "column",
              minHeight: 0,
              overflow: "hidden",
            }}
          >
            <iframe
              ref={dashFrameRef}
              title={`${activeProject.name} · Live Project Dashboard`}
              src={embeddedDashboardSrc}
              onLoad={() => {
                const win = dashFrameRef.current?.contentWindow;
                if (!win) return;
                win.postMessage({ type: "ultimatool:theme", theme: resolved }, "*");
                if (isDashboardTab(view)) {
                  win.postMessage({ type: "ultimatool:tab", tab: view }, "*");
                }
                if (pendingFocusRef.current) {
                  const p = pendingFocusRef.current;
                  pendingFocusRef.current = null;
                  win.postMessage({ type: "ultimatool:focus", kind: p.kind, id: p.id, nodeId: p.nodeId }, "*");
                }
              }}
              style={{
                flex: 1,
                width: "100%",
                height: "100%",
                border: "none",
                background: "var(--bg-app)",
              }}
            />
          </main>
        )}

        {/* Honest Empty State when a Dashboard Tab is selected without an open project / daemon */}
        {isDashboardTab(view) && (!activeProject || !embeddedDashboardSrc) && activeDashboardMeta && (
          <main className="empty-state">
            <activeDashboardMeta.Icon size={36} color="var(--text-muted)" />
            <h2 style={{ margin: "6px 0 0", fontSize: 20 }}>{activeDashboardMeta.label}</h2>
            <p style={{ margin: 0, maxWidth: 460, color: "var(--text-secondary)" }}>
              {activeProject
                ? `Connect to multitool-daemon to stream live ${activeDashboardMeta.label.toLowerCase()} for ${activeProject.name}.`
                : `Open a project with a .harness folder to view ${activeDashboardMeta.description.toLowerCase()}.`}
            </p>
            {!activeProject && (
              <button className="primary" onClick={handleOpenProject} style={{ marginTop: 8 }}>
                <FolderOpen size={14} /> Open Project…
              </button>
            )}
          </main>
        )}

        {view === "settings" && (
          <SettingsCenter
            themePreference={preference}
            onThemeChange={setPreference}
            daemon={daemon}
            activeProject={activeProject}
            authorizedAdapters={authorizedAdapters}
            settings={settingsSnapshot}
            hooks={hooks}
            chatsCount={chats.length}
            activeSection={settingsSection}
            onSectionChange={setSettingsSection}
            onRefresh={() => {
              void refreshSettings();
              void refreshProjectData();
            }}
            onCreateHook={(h) => void handleCreateHook(h)}
            onDeleteHook={(n, s) => void handleDeleteHook(n, s)}
            onToggleHook={(n, s, enabled) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void toggleHookBridge({ data_dir: dataDir, root }, n, s, enabled).then((updated) => {
                if (updated) setHooks(updated);
              });
            }}
            onBindProtocol={(protoName, off) => {
              const target = chats.find((c) => c.id === activeChatId);
              if (!dataDir || !target) return;
              const root = target.projectRoot || activeProject?.root || ".";
              void sendSessionControl(
                { data_dir: dataDir, root, session_id: target.sessionId },
                target.tabId,
                "protocol",
                off ? { off: true } : { name: protoName }
              ).then(() => {
                pushToast("callback", "Protocol", off ? "Protocol stopped" : `Proposed protocol ${protoName}`);
              });
            }}
            onOpenProject={handleOpenProject}
            onToggleComputerStop={(stop) => {
              if (!dataDir) return;
              void (stop ? computerStop(dataDir) : computerResume(dataDir)).then(() => {
                void refreshSettings();
              });
            }}
            onSaveDefaults={(patch) => void handleSaveSettingsDefaults(patch)}
            onSaveCommsAdmin={(patch) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void saveCommsAdminSettings({ data_dir: dataDir, root }, patch).then((snap) => {
                if (snap) setSettingsSnapshot(snap);
                pushToast("callback", "Settings Saved", "Configuration updated.");
              });
            }}
            onTelegramStepDown={() => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void telegramMeshStepDown({ data_dir: dataDir, root }).then((ok) => {
                pushToast("callback", "Telegram Mesh", ok ? "Step-down requested" : "Step-down unavailable");
              });
            }}
            onManageProfile={(action, profName) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void manageProfile({ data_dir: dataDir, root }, action, profName).then((r) => {
                if (r.settings) setSettingsSnapshot(r.settings);
                pushToast("callback", "Profiles", `${action}: ${profName}`);
              });
            }}
            onManageTeam={(action, opts) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void manageTeam({ data_dir: dataDir, root }, action, opts).then((r) => {
                if (r.settings) setSettingsSnapshot(r.settings);
                pushToast("callback", "Team", "Team configuration updated.");
              });
            }}
            onStopMonitor={(id) => void handleStopMonitor(id)}
            onImportZip={() => void handleImportZip()}
            providerAuth={providerAuth}
            onOauthLogin={(prov, prof) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void providerOauthLogin({ data_dir: dataDir, root }, prov, prof).then((res) => {
                if (res.providers) setProviderAuth(res.providers);
                pushToast("callback", "OAuth Sign-In", `Started login for ${prov}`);
              });
            }}
            onOauthLogout={(prov) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void providerOauthLogout({ data_dir: dataDir, root }, prov).then((res) => {
                if (res.providers) setProviderAuth(res.providers);
                pushToast("callback", "OAuth Sign-Out", `Signed out ${prov}`);
              });
            }}
            tunnelState={tunnelState}
            onTunnelAction={(action) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void dashboardTunnelAction({ data_dir: dataDir, root }, action).then((st) => {
                setTunnelState(st);
                if (action !== "status") {
                  pushToast("callback", "Dashboard Tunnel", st.open ? `Tunnel open: ${st.url ?? "active"}` : "Tunnel closed");
                }
              });
            }}
            onTestVoiceMic={() => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void testVoiceStatus({ data_dir: dataDir, root }).then((st) => {
                pushToast("callback", "Voice Check", st.summary || (st.ok ? "Voice ready" : "Voice unavailable"));
              });
            }}
            onDownloadVoiceModel={(model) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void downloadVoiceModel({ data_dir: dataDir, root }, model).then((res) => {
                pushToast("callback", "Whisper Model", res.message || `Downloading ${model}`);
              });
            }}
            routerRules={routerRules}
            onSaveRouterRules={(rules) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void saveRouterRules({ data_dir: dataDir, root }, rules).then((saved) => {
                if (saved) setRouterRules(saved);
                pushToast("callback", "Router Rules", `Saved ${rules.length} rule(s)`);
              });
            }}
            onMigrateJournal={(params) => {
              if (!dataDir || !activeProject) return;
              void migrateJournalStorage({ data_dir: dataDir, root: activeProject.root }, params).then((res) => {
                pushToast("callback", "Journal Migrate", res.ok ? `Migrated to ${params.adapter}` : res.error || "Migration failed");
              });
            }}
            chatsList={chats}
            onOpenChatFromSettings={(cid) => {
              handleSelectChat(cid);
              setView("chat");
            }}
            onEditChatFromSettings={(cid) => void handleOpenChatEdit(cid)}
            onExportChatZipFromSettings={(cid) => void handleDumpZip(cid)}
            onDeleteChatSession={(cid, sid) => {
              if (sid && dataDir && activeProject) {
                void deleteChatSession({ data_dir: dataDir, root: activeProject.root }, sid);
              }
              handleDeleteChat(cid);
            }}
            onSaveApiKey={(prov, key) => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void saveProviderApiKey({ data_dir: dataDir, root }, prov, key).then((r) => {
                if (r.settings) setSettingsSnapshot(r.settings);
                pushToast("callback", "API Key", r.ok ? `Saved API key for ${prov}` : `Failed to save API key`);
              });
            }}
            onSyncMcp={() => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void syncMcpServers({ data_dir: dataDir, root }).then((r) => {
                if (r.settings) setSettingsSnapshot(r.settings);
                pushToast("callback", "MCP Sync", `Synced ${r.synced} new MCP server(s) (${r.total} total)`);
              });
            }}
            onInstallChromeBridge={() => {
              if (!dataDir) return;
              const root = activeProject?.root || ".";
              void installChromeBridge({ data_dir: dataDir, root }).then((r) => {
                pushToast("callback", "Chrome Bridge", r.message);
                void refreshSettings();
              });
            }}
            projectCallbacks={projectCallbacks}
            sessionCallbackUrl={sessionCallbackUrl}
            onToggleCallback={(cbName, on, approve) => {
              if (!dataDir || !activeProject) return;
              const tabId = chats.find((c) => c.id === activeChatId)?.tabId ?? 1;
              void approveAndSubscribeCallback({ data_dir: dataDir, root: activeProject.root }, tabId, cbName, on, approve).then(() => {
                void fetchProjectCallbacks({ data_dir: dataDir, root: activeProject.root }, tabId).then((res) => {
                  setProjectCallbacks(res.callbacks);
                  setSessionCallbackUrl(res.url ?? null);
                });
              });
            }}
            onReloadCallbacks={() => {
              if (!dataDir || !activeProject) return;
              void reloadProjectCallbacks({ data_dir: dataDir, root: activeProject.root }).then((res) => {
                setProjectCallbacks(res.callbacks);
                setSessionCallbackUrl(res.url ?? null);
                pushToast("callback", "Callbacks", `Reloaded ${res.callbacks.length} project callback(s)`);
              });
            }}
          />
        )}
      </div>

      <CommandPalette
        open={paletteOpen}
        chats={chats}
        resolvedTheme={resolved}
        bridgeCtx={dataDir && activeProject ? { data_dir: dataDir, root: activeProject.root } : null}
        onClose={() => setPaletteOpen(false)}
        onNavigate={(next) => setView(next)}
        onFocusDashboard={handleFocusDashboard}
        onInsertRef={handleInsertRef}
        onOpenSettingsSection={(sec) => {
          setSettingsSection(sec);
          setView("settings");
        }}
        onSelectChat={(id) => void handleSelectChat(id)}
        onNewChat={handleNewChat}
        onOpenProject={handleOpenProject}
        onToggleTheme={cycleTheme}
      />

      {/* Explicit Open Project Modal (fallback when native OS picker is unavailable) */}
      {showOpenModal && (
        <div
          role="dialog"
          aria-label="Open Project"
          style={{
            position: "fixed",
            inset: 0,
            background: "rgba(0,0,0,0.6)",
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
            zIndex: 80,
          }}
        >
          <form
            onSubmit={handleOpenProjectSubmit}
            className="card"
            style={{ width: 460, padding: 20, display: "flex", flexDirection: "column", gap: 12, boxShadow: "var(--shadow-modal)" }}
          >
            <h3 style={{ margin: 0 }}>Open Project Folder</h3>
            <p style={{ margin: 0, fontSize: 12.5, color: "var(--text-secondary)" }}>
              Enter the path to any local folder. If it contains a <code>.harness</code> directory, Ultimatool connects its journal, maps, hooks, and pipelines automatically.
            </p>
            <input
              aria-label="Project folder path"
              placeholder="/path/to/your/project"
              value={projectPathInput}
              onChange={(e) => setProjectPathInput(e.target.value)}
              autoFocus
            />
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button type="button" onClick={() => setShowOpenModal(false)}>Cancel</button>
              <button type="submit" className="primary">Open Folder</button>
            </div>
          </form>
        </div>
      )}

      <Notifications
        toasts={toasts}
        zenMode={zenMode}
        onDismiss={(id) => setToasts((prev) => prev.filter((t) => t.id !== id))}
      />

      <LeaveModal
        open={leaveModalChatId !== null}
        onClose={() => setLeaveModalChatId(null)}
        onConfirm={(mode, remember) => {
          const cid = leaveModalChatId;
          setLeaveModalChatId(null);
          if (!cid) return;
          const target = chats.find((c) => c.id === cid);
          if (target && dataDir) {
            const root = target.projectRoot || activeProject?.root || ".";
            void leaveSession({ data_dir: dataDir, root, session_id: target.sessionId }, target.tabId, mode, remember);
          }
          handleCloseTab(cid);
        }}
      />

      <ChatEditModal
        open={chatEditState !== null}
        title={chatEditState?.title ?? ""}
        cards={chatEditState?.cards ?? []}
        onClose={() => setChatEditState(null)}
        onSave={(deletedIndices) => {
          const st = chatEditState;
          setChatEditState(null);
          if (!st || !dataDir || !activeProject) return;
          void saveChatEdit({ data_dir: dataDir, root: activeProject.root }, st.sessionId, st.title, deletedIndices).then((res) => {
            pushToast("callback", "Edit Chat", res.ok ? `Saved copy: ${res.title}` : "Save failed");
            if (res.ok) void refreshProjectData();
          });
        }}
      />

      <RoomsModal
        open={roomsOpen}
        rooms={rooms}
        activeRoomId={activeRoomId}
        messages={roomMessages}
        onSelectRoom={(rid) => {
          setActiveRoomId(rid);
          if (!dataDir) return;
          const root = activeProject?.root || ".";
          void readRoom({ data_dir: dataDir, root }, rid).then(setRoomMessages);
        }}
        onPost={(rid, text) => {
          if (!dataDir) return;
          const root = activeProject?.root || ".";
          void postRoomMessage({ data_dir: dataDir, root }, rid, text).then(() => {
            setRoomMessages((prev) => [...prev, { from: "you", text }]);
          });
        }}
        onCloseRoom={(rid, summary) => {
          if (!dataDir) return;
          const root = activeProject?.root || ".";
          void closeRoom({ data_dir: dataDir, root }, rid, summary).then(() => {
            setRooms((prev) => prev.filter((r) => r.id !== rid));
            pushToast("callback", "Room Closed", `Closed room ${rid}`);
          });
        }}
        onClose={() => setRoomsOpen(false)}
      />

      <SpawnSlaveModal
        open={spawnModalOpen}
        authorizedAdapters={authorizedAdapters}
        journal={journal}
        onClose={() => setSpawnModalOpen(false)}
        onSpawn={(params) => {
          setSpawnModalOpen(false);
          const target = chats.find((c) => c.id === activeChatId);
          const root = target?.projectRoot || activeProject?.root || ".";
          setOrchestrating(true);
          if (dataDir) {
            void orchestraSpawnSlave(
              { data_dir: dataDir, root, session_id: target?.sessionId },
              target?.tabId ?? 1,
              params
            ).then((res) => {
              if (!res.ok) {
                pushToast("callback", "Spawn Slave", res.error || `Failed to spawn @${params.nick}`);
                return;
              }
              pushToast("callback", "Slave Spawned", `Spawned @${params.nick} on journal#${params.task}`);
              spawnedSlaveWindowsRef.current.add(params.nick);
              void spawnSlaveWindow({
                nick: params.nick,
                projectRoot: root,
                adapter: params.adapter,
                model: params.model,
                taskId: params.task,
              });
              setSubagents((prev) =>
                prev.some((s) => s.nick === params.nick)
                  ? prev
                  : [
                      ...prev,
                      {
                        nick: params.nick,
                        session_id: "",
                        adapter: params.adapter,
                        model: params.model,
                        busy: true,
                        task: params.task,
                      },
                    ]
              );
            });
          }
        }}
      />

      <SlaveLogModal
        open={slaveLogState !== null}
        nick={slaveLogState?.nick ?? ""}
        log={slaveLogState?.log ?? ""}
        loading={Boolean(slaveLogState?.loading)}
        onClose={() => setSlaveLogState(null)}
        onRefresh={() => {
          if (!slaveLogState || !dataDir) return;
          const target = chats.find((c) => c.id === activeChatId);
          const root = target?.projectRoot || activeProject?.root || ".";
          setSlaveLogState((prev) => (prev ? { ...prev, loading: true } : null));
          void orchestraReadSlave(
            { data_dir: dataDir, root, session_id: target?.sessionId },
            target?.tabId ?? 1,
            slaveLogState.nick
          ).then((log) => {
            setSlaveLogState((prev) => (prev ? { ...prev, log, loading: false } : null));
          });
        }}
        onCloseSlave={() => {
          if (!slaveLogState) return;
          const nick = slaveLogState.nick;
          const target = chats.find((c) => c.id === activeChatId);
          const root = target?.projectRoot || activeProject?.root || ".";
          if (dataDir) {
            void orchestraCloseSlave(
              { data_dir: dataDir, root, session_id: target?.sessionId },
              target?.tabId ?? 1,
              nick
            );
          }
          void closeSlaveWindow(nick);
          spawnedSlaveWindowsRef.current.delete(nick);
          setSubagents((prev) => prev.filter((s) => s.nick !== nick));
          setSlaveLogState(null);
          pushToast("callback", "Slave Closed", `Closed slave @${nick}`);
        }}
      />
    </div>
  );
}
