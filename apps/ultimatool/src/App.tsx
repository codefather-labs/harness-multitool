import { useCallback, useEffect, useState, type FormEvent } from "react";
import {
  FolderOpen,
  GitBranch,
  LayoutDashboard,
  MessageSquare,
  Monitor,
  Moon,
  Settings,
  Sun,
} from "lucide-react";
import { useTheme } from "./lib/theme";
import {
  ADAPTER_MODELS,
  createEmptyChat,
  createHookBridge,
  deleteHookBridge,
  fetchDaemonStatus,
  fetchDashboardSnapshot,
  fetchGraphMaps,
  fetchHooks,
  fetchProjectSessionMessages,
  fetchProjectSessions,
  getDefaultDataDir,
  inferAdapterFromModel,
  inspectProject,
  isTauriRuntime,
  pickProjectFolder,
  type ActiveMode,
  type AdapterKind,
  type ChatSession,
  type DaemonStatus,
  type GraphMapSummary,
  type HookScope,
  type JournalItem,
  type MessageHookItem,
  type OpenedProject,
  type ToastItem,
  type VerifierGateStatus,
} from "./lib/ipc";
import { UltimatoolLogo } from "./components/UltimatoolLogo";
import { Workspace } from "./components/Workspace";
import { NativeDashboard } from "./components/NativeDashboard";
import { KnowledgeGraph } from "./components/KnowledgeGraph";
import { SettingsCenter } from "./components/SettingsCenter";
import { Notifications } from "./components/Notifications";

export type AppView = "chat" | "dashboard" | "graph" | "settings";

const PROJECTS_KEY = "ultimatool-opened-projects";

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

  const [hooks, setHooks] = useState<MessageHookItem[]>([]);
  const [journal, setJournal] = useState<JournalItem[]>([]);
  const [maps, setMaps] = useState<GraphMapSummary[]>([]);
  const [mapsCount, setMapsCount] = useState(0);
  const [monitorsCount, setMonitorsCount] = useState(0);
  const [verifierGate, setVerifierGate] = useState<VerifierGateStatus | undefined>(undefined);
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
      const st = await fetchDaemonStatus(dir);
      if (alive) setDaemon(st);
    })();
    return () => {
      alive = false;
    };
  }, []);

  const refreshProjectData = useCallback(async () => {
    if (!activeProject || !dataDir) {
      setJournal([]);
      setMaps([]);
      setMapsCount(0);
      setMonitorsCount(0);
      setVerifierGate(undefined);
      return;
    }
    const ctx = { data_dir: dataDir, root: activeProject.root };
    const [dash, graphMaps, loadedHooks, loadedSessions] = await Promise.all([
      fetchDashboardSnapshot(ctx),
      fetchGraphMaps(ctx),
      fetchHooks(ctx),
      fetchProjectSessions(ctx),
    ]);
    setDaemon((prev) => ({ ...prev, connected: dash.connected }));
    setJournal([...dash.pending, ...dash.inProgress, ...dash.verified]);
    setMaps(graphMaps);
    setMapsCount(dash.mapsCount || graphMaps.length);
    setMonitorsCount(dash.monitorsCount);
    setVerifierGate(dash.verifierGate);
    setHooks(loadedHooks);

    if (loadedSessions.length > 0) {
      const firstSession = loadedSessions[0];
      const firstMessages = await fetchProjectSessionMessages(ctx, firstSession.id, 150);
      const mapped: ChatSession[] = loadedSessions.map((s, idx) => {
        const adapter = inferAdapterFromModel(s.model);
        return {
          id: `session:${s.id}`,
          sessionId: s.id,
          nick: s.nick,
          title: s.nick ? `${s.nick} · ${s.title}` : s.title,
          projectRoot: activeProject.root,
          adapter,
          model: s.model || ADAPTER_MODELS[adapter],
          mode: "chat",
          messages: idx === 0 ? firstMessages : [],
          loaded: idx === 0,
        };
      });
      setChats((prev) => {
        const localOnly = prev.filter((c) => !c.sessionId && (c.messages.length > 0 || c.projectRoot !== activeProject.root));
        const byId = new Map(prev.map((c) => [c.id, c]));
        const merged = mapped.map((m) => {
          const existing = byId.get(m.id);
          if (existing && existing.loaded && !m.loaded) {
            return { ...m, messages: existing.messages, loaded: true };
          }
          return m;
        });
        return [...merged, ...localOnly];
      });
      setActiveChatId((current) => {
        if (current.startsWith("session:") && loadedSessions.some((s) => `session:${s.id}` === current)) {
          return current;
        }
        return `session:${firstSession.id}`;
      });
    }
  }, [activeProject, dataDir]);

  const handleSelectChat = useCallback(
    async (chatId: string) => {
      setActiveChatId(chatId);
      const target = chats.find((c) => c.id === chatId);
      if (!target?.sessionId || target.loaded || !activeProject || !dataDir) return;
      const msgs = await fetchProjectSessionMessages(
        { data_dir: dataDir, root: activeProject.root },
        target.sessionId,
        150
      );
      setChats((prev) =>
        prev.map((c) => (c.id === chatId ? { ...c, messages: msgs, loaded: true } : c))
      );
    },
    [chats, activeProject, dataDir]
  );

  useEffect(() => {
    void refreshProjectData();
  }, [refreshProjectData]);

  const attachProject = (proj: OpenedProject) => {
    setProjects((prev) => [proj, ...prev.filter((p) => p.root !== proj.root)]);
    setActiveProjectRoot(proj.root);
    setToasts((prev) => [
      ...prev,
      {
        id: `proj-${Date.now()}`,
        kind: "system",
        title: `Opened ${proj.name}`,
        text: proj.has_harness
          ? "Connected via shared .harness project contract."
          : "Opened folder (no .harness directory yet).",
      },
    ]);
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
    const next = createEmptyChat(activeProject?.root);
    setChats((prev) => [next, ...prev]);
    setActiveChatId(next.id);
    setView("chat");
  };

  const handleDeleteChat = (id: string) => {
    setChats((prev) => {
      const next = prev.filter((c) => c.id !== id);
      if (next.length === 0) {
        const fresh = createEmptyChat(activeProject?.root);
        setActiveChatId(fresh.id);
        return [fresh];
      }
      if (activeChatId === id) {
        setActiveChatId(next[0].id);
      }
      return next;
    });
  };

  const handleSendMessage = (chatId: string, text: string) => {
    const now = new Date().toTimeString().slice(0, 5);
    setChats((prev) =>
      prev.map((c) => {
        if (c.id !== chatId) return c;
        const title = c.messages.length === 0 ? text.slice(0, 42) : c.title;
        return {
          ...c,
          title,
          messages: [...c.messages, { id: `m-${Date.now()}`, role: "user", time: now, text }],
        };
      })
    );
  };

  const handleAdapterChange = (chatId: string, adapter: AdapterKind) => {
    setChats((prev) =>
      prev.map((c) => (c.id !== chatId ? c : { ...c, adapter, model: ADAPTER_MODELS[adapter] }))
    );
  };

  const handleModeChange = (chatId: string, mode: ActiveMode) => {
    setChats((prev) => prev.map((c) => (c.id !== chatId ? c : { ...c, mode })));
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

  return (
    <div className="app-shell">
      {/* Minimal Classic Titlebar */}
      <header className="titlebar">
        <div className="titlebar-group">
          <UltimatoolLogo size={24} />
          <strong style={{ letterSpacing: "-0.01em" }}>Harness Ultimatool</strong>
          {activeProject ? (
            <span className="pill">
              <FolderOpen size={11} /> {activeProject.name}
            </span>
          ) : (
            <button onClick={handleOpenProject} style={{ padding: "3px 9px", fontSize: 12 }}>
              <FolderOpen size={12} /> Open Project
            </button>
          )}
        </div>
        <div className="titlebar-group">
          <span className={`pill ${daemon.connected ? "emerald" : ""}`}>
            {daemon.connected ? "Daemon connected" : "Standalone"}
          </span>
          <button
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

      <div className="main-area">
        {/* Slim Navigation Rail */}
        <nav className="rail" aria-label="Primary navigation">
          <button
            aria-label="Chat"
            className={view === "chat" ? "active" : ""}
            onClick={() => setView("chat")}
            title="Chat"
          >
            <MessageSquare size={18} />
          </button>
          <button
            aria-label="Project Dashboard"
            className={view === "dashboard" ? "active" : ""}
            onClick={() => setView("dashboard")}
            title="Project Dashboard (.harness)"
          >
            <LayoutDashboard size={18} />
          </button>
          <button
            aria-label="Knowledge Graph"
            className={view === "graph" ? "active" : ""}
            onClick={() => setView("graph")}
            title="Knowledge Graph (.harness)"
          >
            <GitBranch size={18} />
          </button>
          <button
            aria-label="Settings"
            className={view === "settings" ? "active" : ""}
            onClick={() => setView("settings")}
            title="Settings"
            style={{ marginTop: "auto" }}
          >
            <Settings size={18} />
          </button>
        </nav>

        {view === "chat" && (
          <Workspace
            chats={chats}
            activeChatId={activeChatId}
            projects={projects}
            activeProject={activeProject}
            hooks={hooks}
            journal={journal}
            verifierGate={verifierGate}
            onSelectChat={(id) => void handleSelectChat(id)}
            onNewChat={handleNewChat}
            onDeleteChat={handleDeleteChat}
            onOpenProject={handleOpenProject}
            onSelectProject={setActiveProjectRoot}
            onCloseProject={handleCloseProject}
            onSendMessage={handleSendMessage}
            onAdapterChange={handleAdapterChange}
            onModeChange={handleModeChange}
          />
        )}

        {view === "dashboard" && (
          <NativeDashboard
            project={activeProject}
            journal={journal}
            mapsCount={mapsCount}
            monitorsCount={monitorsCount}
            daemonConnected={daemon.connected}
            verifierGate={verifierGate}
            onOpenProject={handleOpenProject}
            onRefresh={() => void refreshProjectData()}
            onOpenInChat={(entry) => {
              handleSendMessage(activeChatId, `Inspect journal#${entry.id}: ${entry.title}`);
              setView("chat");
            }}
            onOpenGraph={() => setView("graph")}
          />
        )}

        {view === "graph" && (
          <KnowledgeGraph
            project={activeProject}
            maps={maps}
            journal={journal}
            onOpenProject={handleOpenProject}
            onOpenInChat={(entry) => {
              handleSendMessage(activeChatId, `Work on journal#${entry.id}: ${entry.title}`);
              setView("chat");
            }}
          />
        )}

        {view === "settings" && (
          <SettingsCenter
            themePreference={preference}
            onThemeChange={setPreference}
            daemon={daemon}
            activeProject={activeProject}
            hooks={hooks}
            onCreateHook={(h) => void handleCreateHook(h)}
            onDeleteHook={(n, s) => void handleDeleteHook(n, s)}
            onOpenProject={handleOpenProject}
          />
        )}
      </div>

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
        onDismiss={(id) => setToasts((prev) => prev.filter((t) => t.id !== id))}
      />
    </div>
  );
}
