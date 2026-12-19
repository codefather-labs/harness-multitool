import { useState } from "react";
import {
  GitBranch,
  Home,
  LayoutDashboard,
  MessageSquare,
  Monitor,
  Moon,
  Radio,
  Settings,
  Sun,
} from "lucide-react";
import { useTheme } from "./lib/theme";
import {
  INITIAL_HOOKS,
  INITIAL_JOURNAL,
  INITIAL_MESH,
  INITIAL_TABS,
  INITIAL_VERIFIER_GATE,
  RECENT_SESSIONS,
  type ActiveMode,
  type AdapterKind,
  type HookScope,
  type MessageHookItem,
  type TabSession,
  type ToastItem,
} from "./lib/ipc";
import { UltimatoolLogo } from "./components/UltimatoolLogo";
import { SplashStartup } from "./components/SplashStartup";
import { Workspace } from "./components/Workspace";
import { NativeDashboard } from "./components/NativeDashboard";
import { KnowledgeGraph } from "./components/KnowledgeGraph";
import { Overlays, type OverlayKind } from "./components/Overlays";
import { Notifications, SAMPLE_TOASTS } from "./components/Notifications";
import { SettingsCenter } from "./components/SettingsCenter";

export type AppView = "startup" | "workspace" | "dashboard" | "graph" | "settings";

export default function App() {
  const { preference, resolved, setPreference, cycleTheme } = useTheme();
  const [view, setView] = useState<AppView>("startup");
  const [tabs, setTabs] = useState<TabSession[]>(INITIAL_TABS);
  const [activeTabId, setActiveTabId] = useState<string>(INITIAL_TABS[0].id);
  const [hooks, setHooks] = useState<MessageHookItem[]>(INITIAL_HOOKS);
  const [mesh] = useState(INITIAL_MESH);
  const [journal] = useState(INITIAL_JOURNAL);
  const [verifierGate] = useState(INITIAL_VERIFIER_GATE);
  const [overlay, setOverlay] = useState<OverlayKind>("none");
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const master = mesh.find((m) => m.role === "master");
  const meshSummary = master
    ? `Master (${master.node}) · ${mesh.length} nodes`
    : "Standalone Daemon";

  const handleOpenWorkspace = (sessionId?: string) => {
    if (sessionId && tabs.some((t) => t.id === sessionId)) {
      setActiveTabId(sessionId);
    }
    setView("workspace");
  };

  const handleNewTab = () => {
    const idx = tabs.length + 1;
    const next: TabSession = {
      id: `tab-${idx}`,
      title: `session-${idx}`,
      project: "vladcraft-multitool",
      adapter: "Antigravity",
      model: "Gemini Pro",
      mode: "normal",
      node: "linux",
      items: [],
    };
    setTabs((prev) => [...prev, next]);
    setActiveTabId(next.id);
    setView("workspace");
  };

  const handleSendPrompt = (tabId: string, text: string) => {
    const now = new Date().toTimeString().slice(0, 5);
    setTabs((prev) =>
      prev.map((tab) =>
        tab.id !== tabId
          ? tab
          : {
              ...tab,
              items: [
                ...tab.items,
                { id: `u-${Date.now()}`, kind: "user", time: now, text },
              ],
            }
      )
    );
  };

  const handleModeChange = (tabId: string, mode: ActiveMode) => {
    setTabs((prev) => prev.map((t) => (t.id === tabId ? { ...t, mode } : t)));
  };

  const handleAdapterChange = (tabId: string, adapter: AdapterKind) => {
    setTabs((prev) => prev.map((t) => (t.id === tabId ? { ...t, adapter } : t)));
  };

  const handleProtocolAction = (tabId: string, itemId: string, approved: boolean) => {
    setTabs((prev) =>
      prev.map((t) =>
        t.id !== tabId
          ? t
          : {
              ...t,
              items: t.items.map((it) =>
                it.id === itemId ? { ...it, status: approved ? "BOUND" : "DENIED" } : it
              ),
            }
      )
    );
  };

  const ThemeIcon = preference === "system" ? Monitor : resolved === "dark" ? Moon : Sun;

  return (
    <div className="app-shell">
      {/* Native Top Titlebar */}
      <header className="titlebar">
        <div className="titlebar-group">
          <UltimatoolLogo size={24} />
          <strong style={{ letterSpacing: "-0.01em" }}>Harness Ultimatool</strong>
          <span className="pill">vladcraft-multitool</span>
        </div>

        <div className="titlebar-group">
          <span className="pill emerald">
            <Radio size={11} /> {meshSummary}
          </span>
          <button
            aria-label="Switch theme"
            onClick={cycleTheme}
            title={`Theme: ${preference} (${resolved})`}
          >
            <ThemeIcon size={13} />
            <span style={{ textTransform: "capitalize" }}>{preference}</span>
          </button>
        </div>
      </header>

      {/* Navigation Rail + Active Screen */}
      <div className="main-body">
        <nav className="nav-rail" aria-label="Primary navigation">
          <button
            aria-label="Startup Home"
            className={view === "startup" ? "active" : ""}
            onClick={() => setView("startup")}
            title="Startup Home"
          >
            <Home size={17} />
          </button>
          <button
            aria-label="Sessions Workspace"
            className={view === "workspace" ? "active" : ""}
            onClick={() => setView("workspace")}
            title="Sessions Workspace"
          >
            <MessageSquare size={17} />
          </button>
          <button
            aria-label="Native Project Dashboard"
            className={view === "dashboard" ? "active" : ""}
            onClick={() => setView("dashboard")}
            title="Native Project Dashboard"
          >
            <LayoutDashboard size={17} />
          </button>
          <button
            aria-label="Knowledge Graph"
            className={view === "graph" ? "active" : ""}
            onClick={() => setView("graph")}
            title="Knowledge Graph"
          >
            <GitBranch size={17} />
          </button>
          <button
            aria-label="Settings Control Center"
            className={view === "settings" ? "active" : ""}
            onClick={() => setView("settings")}
            title="Settings"
            style={{ marginTop: "auto" }}
          >
            <Settings size={17} />
          </button>
        </nav>

        {view === "startup" && (
          <SplashStartup
            sessions={RECENT_SESSIONS}
            meshSummary={meshSummary}
            onOpenWorkspace={handleOpenWorkspace}
            onOpenSettings={() => setView("settings")}
          />
        )}

        {view === "workspace" && (
          <Workspace
            tabs={tabs}
            activeTabId={activeTabId}
            mesh={mesh}
            hooks={hooks}
            journal={journal}
            verifierGate={verifierGate}
            onSelectTab={setActiveTabId}
            onNewTab={handleNewTab}
            onSendPrompt={handleSendPrompt}
            onModeChange={handleModeChange}
            onAdapterChange={handleAdapterChange}
            onProtocolAction={handleProtocolAction}
            onOpenHooksSettings={() => setView("settings")}
          />
        )}

        {view === "dashboard" && (
          <NativeDashboard
            project="vladcraft-multitool"
            journal={journal}
            mesh={mesh}
            verifierGate={verifierGate}
            onOpenInSession={(entry) => {
              handleSendPrompt(activeTabId, `Inspect journal#${entry.id}: ${entry.title}`);
              setView("workspace");
            }}
            onOpenGraph={() => setView("graph")}
          />
        )}

        {view === "graph" && (
          <KnowledgeGraph
            journal={journal}
            onOpenInSession={(entry) => {
              handleSendPrompt(activeTabId, `Work on journal#${entry.id}: ${entry.title}`);
              setView("workspace");
            }}
          />
        )}

        {view === "settings" && (
          <SettingsCenter
            themePreference={preference}
            onThemeChange={setPreference}
            mesh={mesh}
            hooks={hooks}
            onCreateHook={(hook) => {
              setHooks((prev) => [...prev.filter((h) => !(h.name === hook.name && h.scope === hook.scope)), hook]);
              setToasts((prev) => [
                ...prev,
                { id: `hk-${Date.now()}`, kind: "hook", title: `HOOK · ${hook.name} [${hook.scope}]`, text: `Saved ${hook.event} hook` },
              ]);
            }}
            onDeleteHook={(name: string, scope: HookScope) => {
              setHooks((prev) => prev.filter((h) => !(h.name === name && h.scope === scope)));
            }}
            onTriggerOverlay={(kind) => setOverlay(kind)}
            onShowAllToasts={() => setToasts(SAMPLE_TOASTS)}
          />
        )}
      </div>

      <Overlays
        active={overlay}
        onClose={() => setOverlay("none")}
        onDecision={(summary) =>
          setToasts((prev) => [
            ...prev,
            { id: `sys-${Date.now()}`, kind: "system", title: "SYSTEM", text: summary },
          ])
        }
      />

      <Notifications
        toasts={toasts}
        onDismiss={(id) => setToasts((prev) => prev.filter((t) => t.id !== id))}
      />
    </div>
  );
}
