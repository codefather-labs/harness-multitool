import { useEffect, useState, type FormEvent } from "react";
import {
  Activity,
  Bell,
  BookOpen,
  Bot,
  Copy,
  Cpu,
  Download,
  Gamepad2,
  GitMerge,
  KeyRound,
  Layout,
  MessageSquare,
  Mic,
  Palette,
  Plus,
  QrCode,
  RefreshCw,
  Save,
  Send,
  Shield,
  Sliders,
  Trash2,
  Users,
  Wrench,
} from "lucide-react";
import {
  ADAPTER_MODELS,
  providerToAdapterKind,
  type AuthorizedAdapter,
  type ChatSession,
  type CommsAdminSettingsPatch,
  type DaemonStatus,
  type DashboardTunnelState,
  type HookEventKind,
  type HookScope,
  type MessageHookItem,
  type OpenedProject,
  type ProjectCallbackInfo,
  type ProviderAuthItem,
  type RouterRuleItem,
  type SettingsDefaultsPatch,
  type SettingsSnapshot,
} from "../lib/ipc";
import type { ThemePreference } from "../lib/theme";
import { MobileQrSettings } from "./MobileQrSettings";
import { SelectMenu } from "./SelectMenu";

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
  "Mobile QR",
  "Profiles",
  "Theme",
  "Behaviour",
  "Protocols",
  "Journal",
  "Chats",
  "Games",
  "Pipelines",
  "Team",
] as const;

export type SettingsSection = (typeof SETTINGS_SECTIONS)[number];

const SETTINGS_GROUPS: Array<{ label: string; items: SettingsSection[] }> = [
  { label: "CORE", items: ["Provider", "Tools", "Policy", "Memory", "Router"] },
  { label: "INTERFACE", items: ["Frontend", "Callbacks", "Telegram", "Voice", "Mobile QR"] },
  { label: "WORKSPACE", items: ["Profiles", "Theme", "Behaviour", "Protocols", "Journal", "Chats", "Games", "Pipelines", "Team"] },
];

const SECTION_ICONS: Record<SettingsSection, typeof Cpu> = {
  Provider: Bot,
  Tools: Wrench,
  Policy: Shield,
  Memory: Cpu,
  Router: Activity,
  Frontend: Layout,
  Callbacks: Bell,
  Telegram: Send,
  Voice: Mic,
  "Mobile QR": QrCode,
  Profiles: Users,
  Theme: Palette,
  Behaviour: Sliders,
  Protocols: BookOpen,
  Journal: BookOpen,
  Chats: MessageSquare,
  Games: Gamepad2,
  Pipelines: GitMerge,
  Team: Users,
};

interface Props {
  themePreference: ThemePreference;
  onThemeChange: (pref: ThemePreference) => void;
  daemon: DaemonStatus;
  activeProject: OpenedProject | null;
  authorizedAdapters: AuthorizedAdapter[];
  settings: SettingsSnapshot | null;
  hooks: MessageHookItem[];
  chatsCount: number;
  activeSection?: SettingsSection;
  onSectionChange?: (section: SettingsSection) => void;
  onRefresh: () => void;
  onCreateHook: (hook: MessageHookItem) => void;
  onDeleteHook: (name: string, scope: HookScope) => void;
  onToggleHook?: (name: string, scope: HookScope, enabled: boolean) => void;
  onBindProtocol?: (name: string, off?: boolean) => void;
  onOpenProject: () => void;
  onToggleComputerStop?: (stop: boolean) => void;
  onSaveDefaults?: (patch: SettingsDefaultsPatch) => void;
  onSaveCommsAdmin?: (patch: CommsAdminSettingsPatch) => void;
  onTelegramStepDown?: () => void;
  onManageProfile?: (action: "add" | "delete" | "use", name: string) => void;
  onManageTeam?: (action: "add_member" | "remove_member" | "set_remote", opts: { name?: string; admin?: boolean; remote?: string }) => void;
  onStopMonitor?: (id: string) => void;
  onImportZip?: () => void;
  onSaveApiKey?: (provider: string, key: string) => void;
  providerAuth?: ProviderAuthItem[];
  onOauthLogin?: (provider: string, profile?: string) => void;
  onOauthLogout?: (provider: string) => void;
  tunnelState?: DashboardTunnelState;
  onTunnelAction?: (action: "status" | "open" | "close") => void;
  onTestVoiceMic?: () => void;
  onDownloadVoiceModel?: (model: string) => void;
  routerRules?: RouterRuleItem[];
  onSaveRouterRules?: (rules: RouterRuleItem[]) => void;
  onMigrateJournal?: (params: { adapter: string; url: string; database: string; user: string; password: string }) => void;
  chatsList?: ChatSession[];
  onOpenChatFromSettings?: (chatId: string) => void;
  onEditChatFromSettings?: (chatId: string) => void;
  onExportChatZipFromSettings?: (chatId: string) => void;
  onDeleteChatSession?: (chatId: string, sessionId?: string) => void;
  onSyncMcp?: () => void;
  onInstallChromeBridge?: () => void;
  projectCallbacks?: ProjectCallbackInfo[];
  sessionCallbackUrl?: string | null;
  onToggleCallback?: (name: string, on: boolean, approve: boolean) => void;
  onReloadCallbacks?: () => void;
}

function StatRow({ label, value }: { label: string; value: string | number | null | undefined }) {
  return (
    <div
      style={{
        display: "flex",
        justifyContent: "space-between",
        alignItems: "center",
        padding: "9px 0",
        borderBottom: "1px solid var(--border-subtle)",
        gap: 12,
      }}
    >
      <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>{label}</span>
      <span className="mono" style={{ fontSize: 12.25, fontWeight: 600, color: "var(--text-primary)" }}>
        {value === undefined || value === null || value === "" ? "—" : String(value)}
      </span>
    </div>
  );
}

function SectionHeading({ title, subtitle }: { title: string; subtitle: string }) {
  return (
    <div style={{ marginBottom: 4 }}>
      <h2 style={{ margin: 0, fontSize: 20, fontWeight: 650, letterSpacing: "-0.02em" }}>{title}</h2>
      <p style={{ margin: "4px 0 0", fontSize: 12.75, color: "var(--text-secondary)" }}>{subtitle}</p>
    </div>
  );
}

export function SettingsCenter({
  themePreference,
  onThemeChange,
  daemon,
  activeProject,
  authorizedAdapters,
  settings,
  hooks,
  chatsCount,
  activeSection,
  onSectionChange,
  onRefresh,
  onCreateHook,
  onDeleteHook,
  onToggleHook,
  onBindProtocol,
  onOpenProject,
  onToggleComputerStop,
  onSaveDefaults,
  onSaveCommsAdmin,
  onTelegramStepDown,
  onManageProfile,
  onManageTeam,
  onStopMonitor,
  onImportZip,
  onSaveApiKey,
  providerAuth = [],
  onOauthLogin,
  onOauthLogout,
  tunnelState,
  onTunnelAction,
  onTestVoiceMic,
  onDownloadVoiceModel,
  routerRules = [],
  onSaveRouterRules,
  onMigrateJournal,
  chatsList = [],
  onOpenChatFromSettings,
  onEditChatFromSettings,
  onExportChatZipFromSettings,
  onDeleteChatSession,
  onSyncMcp,
  onInstallChromeBridge,
  projectCallbacks = [],
  sessionCallbackUrl = null,
  onToggleCallback,
  onReloadCallbacks,
}: Props) {
  const [internalSection, setInternalSection] = useState<SettingsSection>("Provider");
  const section = activeSection ?? internalSection;
  const setSection = (next: SettingsSection) => {
    setInternalSection(next);
    onSectionChange?.(next);
  };

  const [name, setName] = useState("");
  const [scope, setScope] = useState<HookScope>("project");
  const [event, setEvent] = useState<HookEventKind>("pre-message");
  const [text, setText] = useState("");
  const [disabledHooks, setDisabledHooks] = useState<Record<string, boolean>>({});

  // Core Settings editable drafts (journal#2951)
  const [apiKeyDraft, setApiKeyDraft] = useState("");
  const [ollamaUrlDraft, setOllamaUrlDraft] = useState(settings?.provider?.ollama_url ?? "http://127.0.0.1:11434");
  const [maxTokensDraft, setMaxTokensDraft] = useState(String(settings?.policy?.max_tokens ?? 64000));
  const [maxTurnsDraft, setMaxTurnsDraft] = useState(settings?.policy?.max_turns != null ? String(settings.policy.max_turns) : "");
  const [maxCostDraft, setMaxCostDraft] = useState(settings?.policy?.max_cost_usd != null ? String(settings.policy.max_cost_usd) : "");
  const [reviewerProviderDraft, setReviewerProviderDraft] = useState(settings?.policy?.zero_trust?.reviewer_provider ?? "");
  const [reviewerModelDraft, setReviewerModelDraft] = useState(settings?.policy?.zero_trust?.reviewer_model ?? "");
  const [compactDraft, setCompactDraft] = useState(settings?.memory?.compact_at_tokens != null ? String(settings.memory.compact_at_tokens) : "");
  const [mapMaxNodesDraft, setMapMaxNodesDraft] = useState(String(settings?.memory?.map_max_nodes ?? 200));
  const [searchMaxLinkedDraft, setSearchMaxLinkedDraft] = useState(String(settings?.memory?.search_max_linked ?? 100));

  // Comms, Workspace & Admin Settings drafts (journal#2952)
  const [tgTokenDraft, setTgTokenDraft] = useState("");
  const [tgUsersDraft, setTgUsersDraft] = useState((settings?.telegram?.allowed_users ?? []).join(", "));
  const [voiceProviderDraft, setVoiceProviderDraft] = useState(settings?.voice?.provider ?? "whisper");
  const [voiceModelDraft, setVoiceModelDraft] = useState(settings?.voice?.model ?? "base");
  const [voiceDeviceDraft, setVoiceDeviceDraft] = useState(settings?.voice?.device ?? "");
  const [newProfileName, setNewProfileName] = useState("");
  const [trackerPlaceDraft, setTrackerPlaceDraft] = useState(settings?.journal?.tracker_place ?? "");
  const [retentionDraft, setRetentionDraft] = useState(String(settings?.pipelines?.retention_days ?? 14));
  const [teamRemoteDraft, setTeamRemoteDraft] = useState(settings?.team?.remote ?? "");
  const [teamMemberDraft, setTeamMemberDraft] = useState("");
  const [teamMemberAdmin, setTeamMemberAdmin] = useState(false);

  // Router rules & Journal migration / tracker token drafts (journal#2974)
  const [rulePattern, setRulePattern] = useState("");
  const [ruleProvider, setRuleProvider] = useState("agy");
  const [ruleModel, setRuleModel] = useState("gemini-4-neon-medium");
  const [trackerTokenDraft, setTrackerTokenDraft] = useState("");
  const [migrateAdapter, setMigrateAdapter] = useState("postgres");
  const [migrateUrl, setMigrateUrl] = useState("postgres://localhost:5432");
  const [migrateDb, setMigrateDb] = useState("harness");
  const [migrateUser, setMigrateUser] = useState("postgres");
  const [migratePass, setMigratePass] = useState("");

  useEffect(() => {
    if (settings?.provider?.ollama_url) setOllamaUrlDraft(settings.provider.ollama_url);
    if (settings?.policy?.max_tokens != null) setMaxTokensDraft(String(settings.policy.max_tokens));
    setMaxTurnsDraft(settings?.policy?.max_turns != null ? String(settings.policy.max_turns) : "");
    setMaxCostDraft(settings?.policy?.max_cost_usd != null ? String(settings.policy.max_cost_usd) : "");
    setCompactDraft(settings?.memory?.compact_at_tokens != null ? String(settings.memory.compact_at_tokens) : "");
    if (settings?.memory?.map_max_nodes != null) setMapMaxNodesDraft(String(settings.memory.map_max_nodes));
    if (settings?.memory?.search_max_linked != null) setSearchMaxLinkedDraft(String(settings.memory.search_max_linked));
    if (settings?.telegram?.allowed_users) setTgUsersDraft(settings.telegram.allowed_users.join(", "));
    if (settings?.voice?.provider) setVoiceProviderDraft(settings.voice.provider);
    if (settings?.voice?.model) setVoiceModelDraft(settings.voice.model);
    if (settings?.voice?.device != null) setVoiceDeviceDraft(settings.voice.device ?? "");
    if (settings?.journal?.tracker_place != null) setTrackerPlaceDraft(settings.journal.tracker_place ?? "");
    if (settings?.pipelines?.retention_days != null) setRetentionDraft(String(settings.pipelines.retention_days));
    if (settings?.team?.remote != null) setTeamRemoteDraft(settings.team.remote ?? "");
  }, [settings]);

  const handleAddHook = (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim() || !text.trim()) return;
    onCreateHook({ name: name.trim(), scope, event, text: text.trim(), enabled: true });
    setName("");
    setText("");
  };

  const telegramLive = (settings?.telegram?.live ?? {}) as Record<string, unknown>;
  const chromeLive = (settings?.tools?.chrome ?? {}) as Record<string, unknown>;
  const computerLive = (settings?.tools?.computer ?? {}) as Record<string, unknown>;
  const computerStopped = computerLive.stopped === true;
  const protocols = settings?.behaviour?.protocols ?? [];
  const monitors = settings?.pipelines?.monitors ?? [];

  return (
    <main style={{ flex: 1, display: "flex", minHeight: 0, overflow: "hidden" }}>
      {/* Grouped 16-section multitool Settings Control Center sidebar */}
      <aside className="settings-sidebar" aria-label="Settings sections">
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            padding: "4px 10px 6px",
          }}
        >
          <span style={{ fontSize: 14, fontWeight: 650, color: "var(--text-primary)" }}>Settings</span>
          <button
            type="button"
            onClick={onRefresh}
            title="Refresh live daemon & config state"
            aria-label="Refresh settings"
            style={{ border: "none", background: "transparent", padding: 4, color: "var(--text-muted)" }}
          >
            <RefreshCw size={13} />
          </button>
        </div>

        {SETTINGS_GROUPS.map((group) => (
          <div key={group.label} style={{ display: "flex", flexDirection: "column", gap: 2 }}>
            <div className="settings-group-label">{group.label}</div>
            {group.items.map((s) => {
              const Icon = SECTION_ICONS[s];
              const active = section === s;
              return (
                <button
                  key={s}
                  type="button"
                  onClick={() => setSection(s)}
                  className={`settings-nav-item ${active ? "active" : ""}`}
                >
                  <Icon
                    size={14}
                    style={{
                      flexShrink: 0,
                      color: active ? "var(--accent-indigo-bright)" : "var(--text-muted)",
                    }}
                  />
                  <span>{s}</span>
                </button>
              );
            })}
          </div>
        ))}
      </aside>

      {/* Spacious Engineering Dot-Grid Settings Canvas */}
      <section className="dot-canvas" style={{ flex: 1, minWidth: 0, padding: "28px 36px", overflowY: "auto" }}>
        <div style={{ maxWidth: 740, width: "100%", minWidth: 0, display: "flex", flexDirection: "column", gap: 18 }}>
          {section === "Provider" && (() => {
            const currentProvider = settings?.provider?.provider ?? "agy";
            const currentModel = settings?.provider?.model ?? "";
            const currentPromptLoad = settings?.provider?.prompt_load ?? "medium";
            const knownProviders = Array.from(
              new Set([
                currentProvider,
                ...authorizedAdapters.map((a) => a.adapter),
                "agy",
                "claude-code",
                "codex",
                "opencode",
                "ollama",
                "chatgpt",
                "anthropic",
                "openai",
              ].filter(Boolean))
            );
            const providerOptions = knownProviders.map((p) => ({
              value: p,
              label: `${p} (${providerToAdapterKind(p)})`,
            }));
            const activeAdapterEntry = authorizedAdapters.find((a) => a.adapter === currentProvider);
            const fallbackModel = ADAPTER_MODELS[providerToAdapterKind(currentProvider)];
            const knownModels = Array.from(
              new Set([
                currentModel,
                ...(activeAdapterEntry?.models ?? []),
                fallbackModel,
              ].filter(Boolean))
            );
            const modelOptions = knownModels.map((m) => ({ value: m, label: m }));
            const promptLoadOptions = [
              { value: "light", label: "light — minimal prompt" },
              { value: "medium", label: "medium — balanced (default)" },
              { value: "full", label: "full — complete docs & specs" },
            ];

            return (
            <>
              <SectionHeading
                title="Provider & Models"
                subtitle="Configure default model adapter, prompt load tier, and inspect live authorized providers."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 4, minWidth: 0 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Default Provider</span>
                  <SelectMenu
                    ariaLabel="Default Provider"
                    value={currentProvider}
                    options={providerOptions}
                    minWidth={230}
                    onChange={(nextProvider) => {
                      const entry = authorizedAdapters.find((a) => a.adapter === nextProvider);
                      const nextModel = entry?.models?.[0] || ADAPTER_MODELS[providerToAdapterKind(nextProvider)];
                      onSaveDefaults?.({ provider: nextProvider, model: nextModel });
                    }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Default Model</span>
                  <SelectMenu
                    ariaLabel="Default Model"
                    value={currentModel || fallbackModel}
                    options={modelOptions}
                    minWidth={230}
                    onChange={(nextModel) => {
                      onSaveDefaults?.({ model: nextModel });
                    }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Harness Prompt Load</span>
                  <SelectMenu
                    ariaLabel="Harness Prompt Load"
                    value={currentPromptLoad}
                    options={promptLoadOptions}
                    minWidth={230}
                    onChange={(nextLoad) => {
                      onSaveDefaults?.({ prompt_load: nextLoad });
                    }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Context Window</span>
                  {(() => {
                    const currentCtx = settings?.provider?.context_window ?? 0;
                    const baseCtxOptions = [
                      { value: "0", label: "Model default" },
                      { value: "32000", label: "32K tokens" },
                      { value: "65536", label: "64K tokens (65536)" },
                      { value: "128000", label: "128K tokens" },
                      { value: "131072", label: "128K tokens (131072)" },
                      { value: "200000", label: "200K tokens" },
                      { value: "1000000", label: "1M tokens" },
                    ];
                    const ctxOptions = baseCtxOptions.some((o) => o.value === String(currentCtx))
                      ? baseCtxOptions
                      : [...baseCtxOptions, { value: String(currentCtx), label: `${currentCtx.toLocaleString()} tokens` }];
                    return (
                      <SelectMenu
                        ariaLabel="Context Window"
                        value={String(currentCtx)}
                        options={ctxOptions}
                        minWidth={230}
                        onChange={(v) => {
                          const n = Number(v);
                          if (!Number.isNaN(n)) onSaveDefaults?.({ context_window: n });
                        }}
                      />
                    );
                  })()}
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Delegate Own Environment</span>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={Boolean(settings?.provider?.delegate_own)}
                    aria-label="Toggle Delegate Own Environment"
                    className="v2-switch"
                    onClick={() => onSaveDefaults?.({ delegate_own: !settings?.provider?.delegate_own })}
                  >
                    <span className="v2-switch-thumb" />
                  </button>
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Delegate Skip Permissions</span>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={Boolean(settings?.provider?.delegate_skip)}
                    aria-label="Toggle Delegate Skip Permissions"
                    className="v2-switch"
                    onClick={() => onSaveDefaults?.({ delegate_skip: !settings?.provider?.delegate_skip })}
                  >
                    <span className="v2-switch-thumb" />
                  </button>
                </div>
                {(() => {
                  const defaultHooks = [
                    { id: "docs-mirror", description: "Checks journal/docs agreement on tool use & stop" },
                    { id: "mode-guide", description: "Reminds to enter plan mode before non-trivial edits" },
                    { id: "workflow-spec", description: "Injects agent-workflow.md on session start & compaction" },
                    { id: "repeat-guard", description: "Warns (2x) and stops (3x) repeated identical tool failures" },
                    { id: "message-hooks", description: "Runs pre-message & post-message behavioral hooks (CON-242)" },
                    { id: "shell-hooks", description: "Runs custom shell & Claude Code settings.json hooks (CON-201)" },
                  ];
                  const hooksList = settings?.provider?.available_hooks?.length
                    ? settings.provider.available_hooks
                    : defaultHooks;
                  const hooksOff = settings?.provider?.hooks_off ?? [];
                  return (
                    <div style={{ padding: "10px 0", borderBottom: "1px solid var(--border-subtle)", display: "flex", flexDirection: "column", gap: 6 }}>
                      <div style={{ color: "var(--text-secondary)", fontSize: 13, fontWeight: 500 }}>
                        Harness Hooks
                      </div>
                      <div style={{ display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: 8, minWidth: 0 }}>
                        {hooksList.map((hook) => {
                          const enabled = !hooksOff.includes(hook.id);
                          return (
                            <div
                              key={hook.id}
                              style={{
                                display: "flex",
                                justifyContent: "space-between",
                                alignItems: "center",
                                gap: 8,
                                minWidth: 0,
                                overflow: "hidden",
                                padding: "6px 10px",
                                borderRadius: 6,
                                border: "1px solid var(--border-subtle)",
                                background: "var(--bg-canvas)",
                              }}
                              title={hook.description}
                            >
                              <div style={{ minWidth: 0 }}>
                                <div style={{ fontSize: 12, fontWeight: 500, color: "var(--text-primary)" }}>{hook.id}</div>
                                <div style={{ fontSize: 10.5, color: "var(--text-muted)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                                  {hook.description}
                                </div>
                              </div>
                              <button
                                type="button"
                                role="switch"
                                aria-checked={enabled}
                                aria-label={`Toggle hook ${hook.id}`}
                                className="v2-switch"
                                onClick={() => {
                                  const nextOff = enabled
                                    ? [...hooksOff, hook.id]
                                    : hooksOff.filter((h) => h !== hook.id);
                                  onSaveDefaults?.({ hooks_off: nextOff });
                                }}
                              >
                                <span className="v2-switch-thumb" />
                              </button>
                            </div>
                          );
                        })}
                      </div>
                    </div>
                  );
                })()}
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 10 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Ollama Server URL</span>
                  <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
                    <input
                      aria-label="Ollama Server URL"
                      value={ollamaUrlDraft}
                      onChange={(e) => setOllamaUrlDraft(e.target.value)}
                      style={{ width: 190 }}
                    />
                    <button
                      type="button"
                      onClick={() => onSaveDefaults?.({ ollama_url: ollamaUrlDraft.trim() })}
                      style={{ padding: "5px 10px" }}
                    >
                      <Save size={12} /> Save
                    </button>
                  </div>
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 10 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>API Key ({currentProvider})</span>
                  <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
                    <input
                      type="password"
                      aria-label="Provider API Key"
                      placeholder="sk-… (stored in config.toml [auth])"
                      value={apiKeyDraft}
                      onChange={(e) => setApiKeyDraft(e.target.value)}
                      style={{ width: 190 }}
                    />
                    <button
                      type="button"
                      onClick={() => {
                        onSaveApiKey?.(currentProvider, apiKeyDraft);
                        setApiKeyDraft("");
                      }}
                      style={{ padding: "5px 10px" }}
                    >
                      <KeyRound size={12} /> Save Key
                    </button>
                  </div>
                </div>
                <StatRow label="Config File" value={settings?.config_path ?? "default"} />
              </div>
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 8 }}>
                <strong style={{ fontSize: 13.5 }}>Authorized Adapters ({authorizedAdapters.length})</strong>
                {authorizedAdapters.length === 0 ? (
                  <div style={{ fontSize: 12.5, color: "var(--text-muted)" }}>
                    Connect to <code>multitool-daemon</code> to inspect authorized adapters and models.
                  </div>
                ) : (
                  authorizedAdapters.map((a) => (
                    <div
                      key={a.adapter}
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        alignItems: "center",
                        padding: "7px 0",
                        borderBottom: "1px solid var(--border-subtle)",
                      }}
                    >
                      <span className="mono" style={{ fontWeight: 600 }}>{a.adapter}</span>
                      <span className="pill">
                        {a.models.length > 0 ? `${a.models.length} models` : "dynamic"}
                      </span>
                    </div>
                  ))
                )}
              </div>

              {/* OAuth Accounts — Sign In / Sign Out (journal#2972) */}
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 8 }}>
                <strong style={{ fontSize: 13.5 }}>OAuth Accounts (Sign In / Sign Out)</strong>
                {(providerAuth.length > 0
                  ? providerAuth
                  : [
                      { provider: "chatgpt", label: "ChatGPT (OpenAI OAuth)", signed_in: false, method: "none" },
                      { provider: "claude-code", label: "Claude Code", signed_in: false, method: "none" },
                      { provider: "codex", label: "Codex CLI", signed_in: false, method: "none" },
                      { provider: "agy", label: "Antigravity (AGY)", signed_in: false, method: "none" },
                    ]
                ).map((item) => (
                  <div
                    key={item.provider}
                    style={{
                      display: "flex",
                      justifyContent: "space-between",
                      alignItems: "center",
                      gap: 10,
                      padding: "7px 0",
                      borderTop: "1px solid var(--border-subtle)",
                    }}
                  >
                    <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                      <strong style={{ fontSize: 13 }}>{item.label}</strong>
                      <span className={`pill ${item.signed_in ? "emerald" : ""}`}>
                        {item.signed_in ? `Signed in (${item.method})` : "Not signed in"}
                      </span>
                    </div>
                    <div style={{ display: "flex", gap: 6 }}>
                      <button
                        type="button"
                        aria-label={`Sign in ${item.provider}`}
                        onClick={() => onOauthLogin?.(item.provider, settings?.active_profile)}
                        style={{ padding: "4px 10px", fontSize: 11.5 }}
                      >
                        Sign In
                      </button>
                      {item.signed_in && (
                        <button
                          type="button"
                          className="danger"
                          aria-label={`Sign out ${item.provider}`}
                          onClick={() => onOauthLogout?.(item.provider)}
                          style={{ padding: "4px 10px", fontSize: 11.5 }}
                        >
                          Sign Out
                        </button>
                      )}
                    </div>
                  </div>
                ))}
              </div>
            </>
            );
          })()}

          {section === "Tools" && (
            <>
              <SectionHeading
                title="Tools, MCP, Chrome Bridge & Computer Use"
                subtitle="Inspect built-in tool capabilities, cross-delegate MCP servers, Chrome extension, and native Computer Use."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12 }}>
                  <div>
                    <strong style={{ fontSize: 13.5 }}>Chrome Extension Bridge & MCP Sync</strong>
                    <div style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 2 }}>
                      Install/reinstall the Native Messaging host or sync MCP servers across delegates (CON-237).
                    </div>
                  </div>
                  <div style={{ display: "flex", gap: 6, flexShrink: 0 }}>
                    {onSyncMcp && (
                      <button type="button" onClick={onSyncMcp} aria-label="Sync MCP Servers">
                        <RefreshCw size={12} /> Sync MCP
                      </button>
                    )}
                    {onInstallChromeBridge && (
                      <button type="button" className="primary" onClick={onInstallChromeBridge} aria-label="Install Chrome Bridge">
                        <Download size={12} /> Install Chrome Bridge
                      </button>
                    )}
                  </div>
                </div>
                <StatRow
                  label="Chrome Extension Bridge"
                  value={chromeLive.connected === true ? "Connected" : "Disconnected"}
                />
                <StatRow label="Enabled Built-in Tools" value={settings?.tools?.enabled?.length ?? 0} />
                <StatRow label="Configured MCP Servers" value={settings?.tools?.mcp_servers?.length ?? 0} />
              </div>
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }} data-testid="computer-use-card">
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12 }}>
                  <div>
                    <strong style={{ fontSize: 13.5 }}>Native Computer Use (CON-250)</strong>
                    <div style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 2 }}>
                      Hybrid Accessibility Tree ([u1]..[uN]) + annotated x/y coordinate-grid screenshots.
                    </div>
                  </div>
                  {onToggleComputerStop && (
                    <button
                      type="button"
                      className={computerStopped ? "emerald" : "danger"}
                      onClick={() => onToggleComputerStop(!computerStopped)}
                      aria-label={computerStopped ? "Resume Computer Use" : "Emergency Stop Computer Use"}
                    >
                      {computerStopped ? "Resume Computer Use" : "Emergency Stop"}
                    </button>
                  )}
                </div>
                <StatRow label="Status" value={computerStopped ? "Paused (Kill-Switch)" : computerLive.available === true ? "Ready" : "Unavailable"} />
                <StatRow label="OS Backend" value={computerLive.backend as string | undefined} />
                <StatRow label="Display / Screenshot" value={computerLive.screenshot_driver as string | undefined} />
                <StatRow label="Input Driver" value={computerLive.input_driver as string | undefined} />
                <StatRow label="Accessibility Driver" value={computerLive.a11y_driver as string | undefined} />
                {typeof computerLive.note === "string" && computerLive.note && (
                  <div style={{ fontSize: 12, color: "var(--text-muted)", paddingTop: 4 }}>{computerLive.note}</div>
                )}
              </div>
              {(settings?.tools?.mcp_servers?.length ?? 0) > 0 && (
                <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 8 }}>
                  <strong style={{ fontSize: 13.5 }}>MCP Servers ({settings?.tools?.mcp_servers?.length ?? 0})</strong>
                  {settings?.tools?.mcp_servers?.map((srv) => {
                    const isOff = (settings?.tools?.mcp_off ?? []).includes(srv);
                    const enabled = !isOff;
                    return (
                      <div
                        key={srv}
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          alignItems: "center",
                          padding: "7px 0",
                          borderTop: "1px solid var(--border-subtle)",
                        }}
                      >
                        <span className="mono" style={{ fontSize: 12.5 }}>{srv}</span>
                        <button
                          type="button"
                          role="switch"
                          aria-checked={enabled}
                          aria-label={`Toggle MCP server ${srv}`}
                          className="v2-switch"
                          onClick={() => onSaveDefaults?.({ mcp_toggle: [srv, !enabled] })}
                        >
                          <span className="v2-switch-thumb" />
                        </button>
                      </div>
                    );
                  })}
                </div>
              )}
            </>
          )}

          {section === "Policy" && (() => {
            const zt = settings?.policy?.zero_trust;
            const ztMode = zt?.mode ?? "off";
            const ztEnabled = ztMode !== "off";
            const ztApprover: "human" | "reviewer" = ztMode === "human" ? "human" : "reviewer";
            const ztOnDanger = zt?.on_danger ?? "escalate";
            return (
            <>
              <SectionHeading
                title="Execution Policy"
                subtitle="Guardrails governing Zero Trust tool approval, plan-first behavior, and per-run caps."
              />
              <div className="card" style={{ padding: 18 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <div>
                    <div style={{ color: "var(--text-primary)", fontSize: 13, fontWeight: 500 }}>Zero Trust Mode</div>
                    <div style={{ color: "var(--text-muted)", fontSize: 11.5 }}>
                      Require explicit approval on every tool call (overrides always-allow and skip-permissions).
                    </div>
                  </div>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={ztEnabled}
                    aria-label="Toggle Zero Trust Mode"
                    className="v2-switch"
                    onClick={() =>
                      onSaveDefaults?.({
                        zero_trust_mode: ztEnabled ? "off" : ztApprover,
                      })
                    }
                  >
                    <span className="v2-switch-thumb" />
                  </button>
                </div>
                {ztEnabled && (
                  <>
                    <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                      <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Zero Trust Approver</span>
                      <SelectMenu
                        ariaLabel="Zero Trust Approver"
                        value={ztApprover}
                        options={[
                          { value: "human", label: "Human — ask user on every tool call" },
                          { value: "reviewer", label: "Security Subagent — isolated AI reviewer" },
                        ]}
                        minWidth={260}
                        onChange={(nextApprover) => {
                          onSaveDefaults?.({
                            zero_trust_mode: nextApprover === "human" ? "human" : "reviewer",
                          });
                        }}
                      />
                    </div>
                    {ztApprover === "reviewer" && (
                      <>
                        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                          <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>On Dangerous Call</span>
                          <SelectMenu
                            ariaLabel="On Dangerous Call"
                            value={ztOnDanger}
                            options={[
                              { value: "escalate", label: "Escalate to human (recommended)" },
                              { value: "deny", label: "Hard deny automatically" },
                            ]}
                            minWidth={260}
                            onChange={(nextOnDanger) => {
                              onSaveDefaults?.({
                                zero_trust_on_danger: nextOnDanger === "deny" ? "deny" : "escalate",
                              });
                            }}
                          />
                        </div>
                        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                          <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Reviewer Provider (optional)</span>
                          {(() => {
                            const reviewerProviders = Array.from(
                              new Set([
                                ...authorizedAdapters.map((a) => a.adapter),
                                "agy",
                                "claude-code",
                                "codex",
                                "opencode",
                                "ollama",
                                "chatgpt",
                                "anthropic",
                                "openai",
                                reviewerProviderDraft,
                              ].filter(Boolean))
                            );
                            const reviewerProviderOpts = [
                              { value: "", label: "Session default" },
                              ...reviewerProviders.map((p) => ({ value: p, label: `${p} (${providerToAdapterKind(p)})` })),
                            ];
                            return (
                              <SelectMenu
                                ariaLabel="Reviewer Provider"
                                value={reviewerProviderDraft}
                                options={reviewerProviderOpts}
                                minWidth={220}
                                onChange={(nextProvider) => {
                                  setReviewerProviderDraft(nextProvider);
                                  if (!nextProvider) {
                                    setReviewerModelDraft("");
                                  } else {
                                    const entry = authorizedAdapters.find((a) => a.adapter === nextProvider);
                                    const nextModel = entry?.models?.[0] || ADAPTER_MODELS[providerToAdapterKind(nextProvider)];
                                    setReviewerModelDraft(nextModel);
                                  }
                                }}
                              />
                            );
                          })()}
                        </div>
                        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                          <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Reviewer Model (optional)</span>
                          {(() => {
                            const targetProvider = reviewerProviderDraft || settings?.provider?.provider || "agy";
                            const entry = authorizedAdapters.find((a) => a.adapter === targetProvider);
                            const fallbackModel = ADAPTER_MODELS[providerToAdapterKind(targetProvider)];
                            const knownModels = Array.from(
                              new Set([
                                reviewerModelDraft,
                                ...(entry?.models ?? []),
                                fallbackModel,
                              ].filter(Boolean))
                            );
                            const reviewerModelOpts = [
                              { value: "", label: "Provider default" },
                              ...knownModels.map((m) => ({ value: m, label: m })),
                            ];
                            return (
                              <SelectMenu
                                ariaLabel="Reviewer Model"
                                value={reviewerModelDraft}
                                options={reviewerModelOpts}
                                minWidth={220}
                                onChange={setReviewerModelDraft}
                              />
                            );
                          })()}
                        </div>
                      </>
                    )}
                  </>
                )}
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Plan First Guard</span>
                  <SelectMenu
                    ariaLabel="Plan First Guard"
                    value={settings?.policy?.plan_first ?? "remind"}
                    options={[
                      { value: "remind", label: "remind — remind before edits" },
                      { value: "always", label: "always — enforce plan mode" },
                      { value: "auto", label: "auto — enter plan automatically" },
                      { value: "never", label: "never — disabled" },
                    ]}
                    minWidth={230}
                    onChange={(nextPlan) => {
                      onSaveDefaults?.({ plan_first: nextPlan });
                    }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Max Output Tokens</span>
                  <input
                    type="number"
                    aria-label="Max Output Tokens"
                    value={maxTokensDraft}
                    onChange={(e) => setMaxTokensDraft(e.target.value)}
                    style={{ width: 150 }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Max Turns per Run (0 = Unlimited)</span>
                  <input
                    type="number"
                    aria-label="Max Turns per Run"
                    placeholder="Unlimited"
                    value={maxTurnsDraft}
                    onChange={(e) => setMaxTurnsDraft(e.target.value)}
                    style={{ width: 150 }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Max Cost USD (0 = Unlimited)</span>
                  <input
                    type="number"
                    step="0.5"
                    aria-label="Max Cost USD"
                    placeholder="Unlimited"
                    value={maxCostDraft}
                    onChange={(e) => setMaxCostDraft(e.target.value)}
                    style={{ width: 150 }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "flex-end", paddingTop: 12 }}>
                  <button
                    type="button"
                    className="primary"
                    onClick={() =>
                      onSaveDefaults?.({
                        max_tokens: Number(maxTokensDraft) || 64000,
                        max_turns: maxTurnsDraft.trim() ? Number(maxTurnsDraft) : 0,
                        max_cost_usd: maxCostDraft.trim() ? Number(maxCostDraft) : 0,
                        reviewer_provider: reviewerProviderDraft.trim(),
                        reviewer_model: reviewerModelDraft.trim(),
                      })
                    }
                  >
                    <Save size={12} /> Save Policy
                  </button>
                </div>
              </div>
            </>
            );
          })()}

          {section === "Memory" && (
            <>
              <SectionHeading
                title="Context & Memory Limits"
                subtitle="Auto-compaction threshold and Knowledge Graph / Journal traversal bounds."
              />
              <div className="card" style={{ padding: 18 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Auto-Compact Threshold (tokens, 0 = 70% default)</span>
                  <input
                    type="number"
                    aria-label="Auto-Compact Threshold"
                    placeholder="70% default"
                    value={compactDraft}
                    onChange={(e) => setCompactDraft(e.target.value)}
                    style={{ width: 150 }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Map Max Nodes (CON-114)</span>
                  <input
                    type="number"
                    aria-label="Map Max Nodes"
                    value={mapMaxNodesDraft}
                    onChange={(e) => setMapMaxNodesDraft(e.target.value)}
                    style={{ width: 150 }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "8px 0", borderBottom: "1px solid var(--border-subtle)", gap: 12 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Journal Search Max Linked (CON-118)</span>
                  <input
                    type="number"
                    aria-label="Journal Search Max Linked"
                    value={searchMaxLinkedDraft}
                    onChange={(e) => setSearchMaxLinkedDraft(e.target.value)}
                    style={{ width: 150 }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "flex-end", paddingTop: 12 }}>
                  <button
                    type="button"
                    className="primary"
                    onClick={() =>
                      onSaveDefaults?.({
                        compact_at_tokens: compactDraft.trim() ? Number(compactDraft) : 0,
                        map_max_nodes: Number(mapMaxNodesDraft) || 200,
                        search_max_linked: Number(searchMaxLinkedDraft) || 100,
                      })
                    }
                  >
                    <Save size={12} /> Save Memory Limits
                  </button>
                </div>
              </div>
            </>
          )}

          {section === "Router" && (
            <>
              <SectionHeading
                title="Local Daemon & Router"
                subtitle="Live telemetry from multitool-daemon hosting sessions, memory, and dashboard APIs."
              />
              <div className="card" style={{ padding: 18 }}>
                <StatRow label="Daemon Status" value={daemon.connected ? "Connected" : "Offline"} />
                <StatRow label="PID" value={settings?.router?.pid} />
                <StatRow label="Port" value={settings?.router?.port ?? daemon.address} />
                <StatRow label="Socket Clients" value={settings?.router?.socket_clients} />
                <StatRow label="Memory Ops" value={settings?.router?.memory_ops} />
                <StatRow
                  label="Daemon RSS"
                  value={settings?.router?.rss_mb != null ? `${settings.router.rss_mb} MB` : undefined}
                />
              </div>

              {/* Interactive Router Rules Editor (journal#2974) */}
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <strong style={{ fontSize: 13.5 }}>Task Routing Rules</strong>
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap", alignItems: "center" }}>
                  <input
                    aria-label="Router rule pattern"
                    placeholder="pattern (e.g. code-review)"
                    value={rulePattern}
                    onChange={(e) => setRulePattern(e.target.value)}
                    style={{ flex: 1, minWidth: 130 }}
                  />
                  {(() => {
                    const knownProviders = Array.from(
                      new Set([
                        ruleProvider,
                        ...authorizedAdapters.map((a) => a.adapter),
                        "agy",
                        "claude-code",
                        "codex",
                        "opencode",
                        "ollama",
                        "chatgpt",
                        "anthropic",
                        "openai",
                      ].filter(Boolean))
                    );
                    const providerOpts = knownProviders.map((p) => ({
                      value: p,
                      label: `${p} (${providerToAdapterKind(p)})`,
                    }));
                    const activeEntry = authorizedAdapters.find((a) => a.adapter === ruleProvider);
                    const fallbackModel = ADAPTER_MODELS[providerToAdapterKind(ruleProvider || "agy")];
                    const knownModels = Array.from(
                      new Set([
                        ruleModel,
                        ...(activeEntry?.models ?? []),
                        fallbackModel,
                      ].filter(Boolean))
                    );
                    const modelOpts = knownModels.map((m) => ({ value: m, label: m }));
                    return (
                      <>
                        <SelectMenu
                          ariaLabel="Router rule provider"
                          value={ruleProvider || "agy"}
                          options={providerOpts}
                          minWidth={150}
                          onChange={(nextProvider) => {
                            setRuleProvider(nextProvider);
                            const entry = authorizedAdapters.find((a) => a.adapter === nextProvider);
                            const nextModel = entry?.models?.[0] || ADAPTER_MODELS[providerToAdapterKind(nextProvider)];
                            setRuleModel(nextModel);
                          }}
                        />
                        <SelectMenu
                          ariaLabel="Router rule model"
                          value={ruleModel || fallbackModel}
                          options={modelOpts}
                          minWidth={190}
                          onChange={setRuleModel}
                        />
                      </>
                    );
                  })()}
                  <button
                    type="button"
                    className="primary"
                    aria-label="Add Router Rule"
                    onClick={() => {
                      if (!rulePattern.trim()) return;
                      onSaveRouterRules?.([
                        ...routerRules,
                        { pattern: rulePattern.trim(), provider: ruleProvider.trim() || "agy", model: ruleModel.trim() },
                      ]);
                      setRulePattern("");
                    }}
                  >
                    <Plus size={12} /> Add Rule
                  </button>
                </div>
                {routerRules.length === 0 ? (
                  <div style={{ fontSize: 12, color: "var(--text-muted)" }}>No custom routing rules configured.</div>
                ) : (
                  routerRules.map((r, idx) => (
                    <div
                      key={`${r.pattern}-${idx}`}
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        alignItems: "center",
                        padding: "6px 0",
                        borderTop: "1px solid var(--border-subtle)",
                      }}
                    >
                      <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                        <span className="pill mono">{r.pattern}</span>
                        <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                          → {r.provider} · {r.model}
                        </span>
                      </div>
                      <button
                        type="button"
                        aria-label={`Delete router rule ${r.pattern}`}
                        onClick={() => onSaveRouterRules?.(routerRules.filter((_, i) => i !== idx))}
                        style={{ border: "none", background: "transparent", color: "var(--text-muted)" }}
                      >
                        <Trash2 size={13} />
                      </button>
                    </div>
                  ))
                )}
              </div>
            </>
          )}

          {section === "Frontend" && (
            <>
              <SectionHeading
                title="Desktop Frontend & Project"
                subtitle="Harness Ultimatool shares the .harness/ workspace contract directly with multitool CLI."
              />
              <div
                className="card"
                style={{
                  padding: 18,
                  display: "flex",
                  justifyContent: "space-between",
                  alignItems: "center",
                  gap: 12,
                }}
              >
                <div>
                  <strong>Active Project</strong>
                  <div className="mono" style={{ fontSize: 12, color: "var(--text-muted)", marginTop: 4 }}>
                    {activeProject ? activeProject.root : "No project attached"}
                  </div>
                </div>
                <button type="button" className="primary" onClick={onOpenProject}>
                  Open Project…
                </button>
              </div>

              {/* Public Dashboard Tunnel Controls (CON-215 / journal#2972) */}
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12 }}>
                  <div>
                    <strong style={{ fontSize: 13.5 }}>Public Dashboard Tunnel (CON-215)</strong>
                    <div style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 2 }}>
                      Open a temporary public HTTPS tunnel to share this project&apos;s live dashboard.
                    </div>
                  </div>
                  <div style={{ display: "flex", gap: 6 }}>
                    {tunnelState?.open ? (
                      <button
                        type="button"
                        className="danger"
                        aria-label="Close Dashboard Tunnel"
                        onClick={() => onTunnelAction?.("close")}
                      >
                        Close Tunnel
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="primary"
                        aria-label="Open Dashboard Tunnel"
                        onClick={() => onTunnelAction?.("open")}
                      >
                        Open Tunnel
                      </button>
                    )}
                    <button
                      type="button"
                      aria-label="Refresh Tunnel Status"
                      onClick={() => onTunnelAction?.("status")}
                    >
                      <RefreshCw size={12} />
                    </button>
                  </div>
                </div>
                <StatRow
                  label="Tunnel Status"
                  value={tunnelState?.open ? "Open" : "Closed"}
                />
                {tunnelState?.url && (
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                    <code className="mono" style={{ fontSize: 11.5, color: "var(--accent-emerald)", overflow: "hidden", textOverflow: "ellipsis" }}>
                      {tunnelState.url}
                    </code>
                    <button
                      type="button"
                      onClick={() => void navigator.clipboard?.writeText(tunnelState.url!)}
                      style={{ padding: "3px 8px", fontSize: 11 }}
                    >
                      <Copy size={11} /> Copy URL
                    </button>
                  </div>
                )}
              </div>
            </>
          )}

          {section === "Callbacks" && (() => {
            const cbList: ProjectCallbackInfo[] =
              projectCallbacks.length > 0
                ? projectCallbacks
                : (settings?.callbacks?.project_callbacks ?? []).map((n) => ({
                    name: n,
                    standing: "unapproved",
                    subscribed: "no",
                  }));
            return (
              <>
                <SectionHeading
                  title="Project Callbacks"
                  subtitle="Approve (SHA-256 pin) and subscribe to custom Rust callbacks in .harness/callbacks/<name>/ (CON-183)."
                />
                <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                    <div style={{ minWidth: 0 }}>
                      <strong style={{ fontSize: 13 }}>Session Callback URL</strong>
                      <div className="mono" style={{ fontSize: 11.5, color: "var(--text-muted)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                        {sessionCallbackUrl || "Attach an active session to view its callback URL"}
                      </div>
                    </div>
                    <div style={{ display: "flex", gap: 6, flexShrink: 0 }}>
                      {sessionCallbackUrl && (
                        <button
                          type="button"
                          onClick={() => void navigator.clipboard?.writeText(sessionCallbackUrl)}
                          aria-label="Copy Callback URL"
                        >
                          <Copy size={12} /> Copy URL
                        </button>
                      )}
                      {onReloadCallbacks && (
                        <button type="button" onClick={onReloadCallbacks} aria-label="Reload Callbacks">
                          <RefreshCw size={12} /> Reload
                        </button>
                      )}
                    </div>
                  </div>
                </div>
                <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                  <strong style={{ fontSize: 13.5 }}>Project Callbacks ({cbList.length})</strong>
                  {cbList.length === 0 ? (
                    <div style={{ fontSize: 13, color: "var(--text-muted)" }}>
                      No custom project callbacks detected{activeProject ? ` in ${activeProject.name}` : ""}.
                    </div>
                  ) : (
                    cbList.map((cb) => {
                      const isSub = cb.subscribed === "yes";
                      const needsApprove = cb.standing !== "approved";
                      return (
                        <div
                          key={cb.name}
                          style={{
                            display: "flex",
                            justifyContent: "space-between",
                            alignItems: "center",
                            gap: 10,
                            padding: "8px 0",
                            borderTop: "1px solid var(--border-subtle)",
                          }}
                        >
                          <div style={{ minWidth: 0 }}>
                            <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                              <strong className="mono" style={{ fontSize: 12.5 }}>{cb.name}</strong>
                              <span className={`pill ${cb.standing === "approved" ? "emerald" : ""}`}>{cb.standing ?? "unapproved"}</span>
                              <span className="pill">{isSub ? "subscribed" : "off"}</span>
                            </div>
                            {cb.description && (
                              <div style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 3 }}>
                                {cb.description}
                              </div>
                            )}
                          </div>
                          {onToggleCallback && (
                            <button
                              type="button"
                              className={isSub ? "" : "primary"}
                              aria-label={`${isSub ? "Unsubscribe" : "Approve and subscribe"} ${cb.name}`}
                              onClick={() => onToggleCallback(cb.name, !isSub, !isSub && needsApprove)}
                            >
                              {isSub ? "Unsubscribe" : needsApprove ? "Approve & Subscribe" : "Subscribe"}
                            </button>
                          )}
                        </div>
                      );
                    })
                  )}
                </div>
              </>
            );
          })()}

          {section === "Telegram" && (
            <>
              <SectionHeading
                title="Telegram & Failover Mesh"
                subtitle="Configure bot credentials, allowed user IDs, and inspect/control Master-Slave fan-out hub."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Bot Token</span>
                  <input
                    type="password"
                    aria-label="Telegram Bot Token"
                    placeholder="123456:ABC-DEF… (leave blank to keep)"
                    value={tgTokenDraft}
                    onChange={(e) => setTgTokenDraft(e.target.value)}
                    style={{ width: 260 }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Allowed User IDs (comma-separated)</span>
                  <input
                    aria-label="Allowed Telegram User IDs"
                    placeholder="12345678, 87654321"
                    value={tgUsersDraft}
                    onChange={(e) => setTgUsersDraft(e.target.value)}
                    style={{ width: 260 }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
                  {onTelegramStepDown && (
                    <button type="button" onClick={onTelegramStepDown}>
                      Mesh Step Down
                    </button>
                  )}
                  <button
                    type="button"
                    className="primary"
                    onClick={() => {
                      const users = tgUsersDraft
                        .split(",")
                        .map((s) => Number(s.trim()))
                        .filter((n) => Number.isFinite(n) && n > 0);
                      onSaveCommsAdmin?.({
                        telegram_token: tgTokenDraft.trim() || undefined,
                        telegram_users: users,
                      });
                      setTgTokenDraft("");
                    }}
                  >
                    <Save size={12} /> Save Telegram
                  </button>
                </div>
              </div>
              <div className="card" style={{ padding: 18 }}>
                <StatRow label="Telegram Enabled" value={telegramLive.on === true ? "Yes" : "No"} />
                <StatRow label="Mesh Role" value={String(telegramLive.role ?? "—")} />
                <StatRow label="Node Name" value={String(telegramLive.node ?? "—")} />
                <StatRow label="Connected Peers" value={telegramLive.peers as number | undefined} />
                <StatRow label="Bound Conversations" value={telegramLive.bound as number | undefined} />
                <StatRow label="Delivered Messages" value={telegramLive.delivered as number | undefined} />
                <StatRow label="Hub Port" value={telegramLive.hub_port as number | undefined} />
              </div>
            </>
          )}

          {section === "Voice" && (
            <>
              <SectionHeading
                title="Voice Transcription"
                subtitle="Configure speech-to-text provider, model, and input device for voice notes."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>STT Provider</span>
                  <SelectMenu
                    ariaLabel="Voice Provider"
                    value={voiceProviderDraft}
                    options={[
                      { value: "whisper", label: "Local Whisper" },
                      { value: "openai", label: "OpenAI Whisper API" },
                      { value: "deepgram", label: "Deepgram" },
                    ]}
                    minWidth={220}
                    onChange={(nextProvider) => {
                      setVoiceProviderDraft(nextProvider);
                      const defaultsByProvider: Record<string, string> = {
                        whisper: "base",
                        openai: "whisper-1",
                        deepgram: "nova-3",
                      };
                      setVoiceModelDraft(defaultsByProvider[nextProvider] ?? "base");
                    }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Model</span>
                  {(() => {
                    const modelsByProvider: Record<string, Array<{ value: string; label: string }>> = {
                      whisper: [
                        { value: "tiny", label: "tiny (116 MB)" },
                        { value: "base", label: "base (208 MB)" },
                        { value: "small", label: "small (639 MB)" },
                        { value: "medium", label: "medium (1.9 GB)" },
                        { value: "parakeet-v3", label: "parakeet-v3 (487 MB)" },
                      ],
                      openai: [
                        { value: "whisper-1", label: "whisper-1" },
                        { value: "gpt-4o-transcribe", label: "gpt-4o-transcribe" },
                        { value: "gpt-4o-mini-transcribe", label: "gpt-4o-mini-transcribe" },
                      ],
                      deepgram: [
                        { value: "nova-3", label: "nova-3" },
                        { value: "nova-2", label: "nova-2" },
                        { value: "enhanced", label: "enhanced" },
                        { value: "base", label: "base" },
                      ],
                    };
                    const baseOpts = modelsByProvider[voiceProviderDraft] ?? modelsByProvider.whisper;
                    const voiceModelOpts =
                      voiceModelDraft && !baseOpts.some((o) => o.value === voiceModelDraft)
                        ? [{ value: voiceModelDraft, label: voiceModelDraft }, ...baseOpts]
                        : baseOpts;
                    return (
                      <SelectMenu
                        ariaLabel="Voice Model"
                        value={voiceModelDraft || baseOpts[0].value}
                        options={voiceModelOpts}
                        minWidth={220}
                        onChange={setVoiceModelDraft}
                      />
                    );
                  })()}
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Input Device</span>
                  <input
                    aria-label="Voice Device"
                    placeholder="System default"
                    value={voiceDeviceDraft}
                    onChange={(e) => setVoiceDeviceDraft(e.target.value)}
                    style={{ width: 220 }}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                  <div style={{ display: "flex", gap: 8 }}>
                    {onTestVoiceMic && (
                      <button type="button" aria-label="Test Voice Mic" onClick={onTestVoiceMic}>
                        <Mic size={12} /> Test Mic
                      </button>
                    )}
                    {onDownloadVoiceModel && (
                      <button
                        type="button"
                        aria-label="Download Whisper Model"
                        onClick={() => onDownloadVoiceModel(voiceModelDraft.trim() || "base")}
                      >
                        <Download size={12} /> Download Model
                      </button>
                    )}
                  </div>
                  <button
                    type="button"
                    className="primary"
                    onClick={() =>
                      onSaveCommsAdmin?.({
                        voice_provider: voiceProviderDraft,
                        voice_model: voiceModelDraft.trim() || "base",
                        voice_device: voiceDeviceDraft.trim(),
                      })
                    }
                  >
                    <Save size={12} /> Save Voice
                  </button>
                </div>
              </div>
            </>
          )}

          {section === "Mobile QR" && (
            <>
              <SectionHeading
                title="Mobile QR & ngrok Tunnel"
                subtitle="Scan from Android Ultimatool to pair with this daemon over LAN or public ngrok HTTPS (CON-254)."
              />
              <MobileQrSettings />
            </>
          )}

          {section === "Profiles" && (
            <>
              <SectionHeading
                title="Multitool Profiles"
                subtitle="Create, switch, or delete isolated provider credential profiles (CON-125)."
              />
              <div className="card" style={{ padding: 18, display: "flex", gap: 8, alignItems: "center" }}>
                <input
                  aria-label="New profile name"
                  placeholder="e.g. work, personal…"
                  value={newProfileName}
                  onChange={(e) => setNewProfileName(e.target.value)}
                  style={{ flex: 1 }}
                />
                <button
                  type="button"
                  className="primary"
                  onClick={() => {
                    if (!newProfileName.trim()) return;
                    onManageProfile?.("add", newProfileName.trim());
                    setNewProfileName("");
                  }}
                >
                  <Plus size={13} /> Add Profile
                </button>
              </div>
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 8 }}>
                {(settings?.profiles ?? ["default"]).map((p) => {
                  const isActive = (settings?.active_profile ?? "default") === p;
                  return (
                    <div
                      key={p}
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        alignItems: "center",
                        padding: "7px 0",
                        borderBottom: "1px solid var(--border-subtle)",
                      }}
                    >
                      <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                        <span className="mono" style={{ fontWeight: 600 }}>{p}</span>
                        {isActive && <span className="pill emerald">active</span>}
                      </div>
                      <div style={{ display: "flex", gap: 6 }}>
                        {!isActive && (
                          <button type="button" onClick={() => onManageProfile?.("use", p)}>
                            Use
                          </button>
                        )}
                        {p !== "default" && (
                          <button
                            type="button"
                            aria-label={`Delete profile ${p}`}
                            onClick={() => onManageProfile?.("delete", p)}
                            style={{ border: "none", background: "transparent", color: "var(--text-muted)" }}
                          >
                            <Trash2 size={13} />
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </>
          )}

          {section === "Theme" && (
            <>
              <SectionHeading
                title="Appearance"
                subtitle="Choose between Matte Graphite Dark, Daylight Alabaster Light, or OS System preference."
              />
              <div className="card" style={{ padding: 18, display: "flex", gap: 10, flexWrap: "wrap" }}>
                {(["dark", "light", "system"] as ThemePreference[]).map((pref) => (
                  <button
                    key={pref}
                    type="button"
                    className={themePreference === pref ? "primary" : ""}
                    onClick={() => onThemeChange(pref)}
                  >
                    {pref === "dark"
                      ? "Dark (Matte Graphite)"
                      : pref === "light"
                        ? "Light (Daylight Alabaster)"
                        : "System"}
                  </button>
                ))}
              </div>
            </>
          )}

          {section === "Behaviour" && (
            <>
              <SectionHeading
                title="Behaviour"
                subtitle="Session exit rules (CON-181), persistent Message Hooks, and behavioral protocols."
              />

              {/* Session Exit & Loss Rules (CON-181) */}
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 8 }}>
                <strong style={{ fontSize: 13.5 }}>Session Lifecycle (CON-181)</strong>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "6px 0", borderBottom: "1px solid var(--border-subtle)" }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>On Exit</span>
                  <SelectMenu
                    ariaLabel="On Exit Behaviour"
                    value={settings?.behaviour?.on_exit ?? "ask"}
                    options={[
                      { value: "ask", label: "Ask every time" },
                      { value: "stop", label: "Stop the agent" },
                      { value: "finish-command", label: "Finish current command" },
                      { value: "finish-work", label: "Let it finish its work" },
                      { value: "keep", label: "Keep running in daemon" },
                    ]}
                    minWidth={220}
                    onChange={(v) => onSaveCommsAdmin?.({ on_exit: v })}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "6px 0" }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>On Accidental Loss</span>
                  <SelectMenu
                    ariaLabel="On Loss Behaviour"
                    value={settings?.behaviour?.on_loss ?? "finish-work"}
                    options={[
                      { value: "stop", label: "Stop the agent" },
                      { value: "finish-command", label: "Finish current command" },
                      { value: "finish-work", label: "Let it finish its work" },
                      { value: "keep", label: "Keep running in daemon" },
                    ]}
                    minWidth={220}
                    onChange={(v) => onSaveCommsAdmin?.({ on_loss: v })}
                  />
                </div>
              </div>

              {/* Add Message Hook Card */}
              <form
                onSubmit={handleAddHook}
                className="card"
                style={{ padding: 18, display: "flex", flexDirection: "column", gap: 14 }}
              >
                <strong style={{ fontSize: 13.5 }}>Add Message Hook</strong>
                <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 1fr) minmax(0, 1.6fr)", gap: 12 }}>
                  <label style={{ display: "flex", flexDirection: "column", gap: 5, fontSize: 12, color: "var(--text-secondary)" }}>
                    <span>Hook Name</span>
                    <input
                      aria-label="New hook name"
                      placeholder="pii-guard"
                      value={name}
                      onChange={(e) => setName(e.target.value)}
                    />
                  </label>
                  <label style={{ display: "flex", flexDirection: "column", gap: 5, fontSize: 12, color: "var(--text-secondary)" }}>
                    <span>Instruction / Protocol Rule</span>
                    <input
                      aria-label="New hook instruction"
                      placeholder="Instruction or protocol note…"
                      value={text}
                      onChange={(e) => setText(e.target.value)}
                    />
                  </label>
                </div>
                <div style={{ display: "flex", alignItems: "flex-end", justifyContent: "space-between", gap: 12, flexWrap: "wrap" }}>
                  <div style={{ display: "flex", gap: 12, flexWrap: "wrap" }}>
                    <div style={{ display: "flex", flexDirection: "column", gap: 5 }}>
                      <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>Scope</span>
                      <SelectMenu
                        ariaLabel="Hook scope"
                        value={scope}
                        options={[
                          { value: "session", label: "session" },
                          { value: "project", label: "project" },
                          { value: "global", label: "global" },
                        ]}
                        onChange={setScope}
                        minWidth={128}
                      />
                    </div>
                    <div style={{ display: "flex", flexDirection: "column", gap: 5 }}>
                      <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>Event</span>
                      <SelectMenu
                        ariaLabel="Hook event"
                        value={event}
                        options={[
                          { value: "on-start", label: "on-start" },
                          { value: "on-compact", label: "on-compact" },
                          { value: "pre-message", label: "pre-message" },
                          { value: "post-message", label: "post-message" },
                          { value: "pre-tool-call", label: "pre-tool-call" },
                          { value: "post-tool-call", label: "post-tool-call" },
                          { value: "pre-cron", label: "pre-cron" },
                          { value: "post-cron", label: "post-cron" },
                          { value: "pre-monitor", label: "pre-monitor" },
                          { value: "post-monitor", label: "post-monitor" },
                          { value: "pre-callback", label: "pre-callback" },
                          { value: "post-callback", label: "post-callback" },
                          { value: "pre-a2a-message", label: "pre-a2a-message" },
                          { value: "post-a2a-message", label: "post-a2a-message" },
                        ]}
                        onChange={setEvent}
                        minWidth={150}
                      />
                    </div>
                  </div>
                  <button type="submit" className="primary">
                    <Plus size={13} /> Add Hook
                  </button>
                </div>
              </form>

              {/* Active Hooks Card */}
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <strong style={{ fontSize: 13.5 }}>Active Hooks ({hooks.length})</strong>
                {hooks.length === 0 ? (
                  <div style={{ color: "var(--text-muted)", fontSize: 12.75 }}>
                    No message hooks configured yet.
                  </div>
                ) : (
                  hooks.map((h) => {
                    const key = `${h.scope}-${h.name}`;
                    const checked = h.enabled !== undefined ? h.enabled : !disabledHooks[key];
                    return (
                      <div
                        key={key}
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          alignItems: "center",
                          gap: 12,
                          padding: "10px 0",
                          borderTop: "1px solid var(--border-subtle)",
                        }}
                      >
                        <div style={{ minWidth: 0 }}>
                          <div style={{ display: "flex", alignItems: "center", gap: 7, flexWrap: "wrap" }}>
                            <strong style={{ fontSize: 13 }}>{h.name}</strong>
                            <span className="pill mono">{h.event}</span>
                            <span className="pill">{h.scope}</span>
                          </div>
                          {h.text && (
                            <div style={{ fontSize: 12.25, color: "var(--text-secondary)", marginTop: 4 }}>
                              {h.text}
                            </div>
                          )}
                        </div>
                        <div style={{ display: "flex", alignItems: "center", gap: 10, flexShrink: 0 }}>
                          <button
                            type="button"
                            role="switch"
                            aria-checked={checked}
                            aria-label={`Toggle hook ${h.name}`}
                            className="v2-switch"
                            onClick={() => {
                              setDisabledHooks((prev) => ({ ...prev, [key]: checked }));
                              onToggleHook?.(h.name, h.scope, !checked);
                            }}
                          >
                            <span className="v2-switch-thumb" />
                          </button>
                          <button
                            type="button"
                            aria-label={`Delete hook ${h.name}`}
                            onClick={() => onDeleteHook(h.name, h.scope)}
                            style={{ border: "none", background: "transparent", padding: 5, color: "var(--text-muted)" }}
                          >
                            <Trash2 size={14} />
                          </button>
                        </div>
                      </div>
                    );
                  })
                )}
              </div>

              {/* Available Protocols Card */}
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <strong style={{ fontSize: 13.5 }}>Available Protocols ({protocols.length})</strong>
                {protocols.length === 0 ? (
                  <div style={{ fontSize: 12.5, color: "var(--text-muted)" }}>
                    No custom protocols found in this project.
                  </div>
                ) : (
                  protocols.map((p, idx) => (
                    <div
                      key={`${p.name}-${idx}`}
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        alignItems: "center",
                        gap: 12,
                        padding: "8px 0",
                        borderTop: "1px solid var(--border-subtle)",
                      }}
                    >
                      <div style={{ minWidth: 0 }}>
                        <strong className="mono" style={{ fontSize: 12.75 }}>{p.name}</strong>
                        {p.summary && (
                          <div style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 2 }}>
                            {p.summary}
                          </div>
                        )}
                      </div>
                      <div style={{ display: "flex", gap: 6, flexShrink: 0, alignItems: "center" }}>
                        {p.source && <span className="pill">{p.source}</span>}
                        {onBindProtocol && p.name && (
                          <button type="button" onClick={() => onBindProtocol(p.name!)} style={{ padding: "3px 9px", fontSize: 11.5 }}>
                            Bind
                          </button>
                        )}
                      </div>
                    </div>
                  ))
                )}
              </div>
            </>
          )}

          {section === "Protocols" && (
            <>
              <SectionHeading
                title="Protocols & Hooks"
                subtitle="Toggle, create, edit, and detach persistent behavioral protocols across on-start, on-compact, pre/post-message, and pre/post-tool-call hooks."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <strong style={{ fontSize: 13.5 }}>Protocol Hooks ({hooks.length})</strong>
                {hooks.length === 0 ? (
                  <div style={{ color: "var(--text-muted)", fontSize: 12.75 }}>
                    No protocol hooks attached yet. Create one below or attach an existing protocol.
                  </div>
                ) : (
                  hooks.map((h) => {
                    const key = `proto-${h.scope}-${h.name}`;
                    const checked = h.enabled !== undefined ? h.enabled : !disabledHooks[`${h.scope}-${h.name}`];
                    return (
                      <div
                        key={key}
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          alignItems: "center",
                          gap: 12,
                          padding: "10px 0",
                          borderTop: "1px solid var(--border-subtle)",
                        }}
                      >
                        <div style={{ minWidth: 0 }}>
                          <div style={{ display: "flex", alignItems: "center", gap: 7, flexWrap: "wrap" }}>
                            <strong style={{ fontSize: 13 }}>{h.name}</strong>
                            <span className="pill mono">{h.event}</span>
                            <span className="pill">{h.scope}</span>
                          </div>
                          {h.text && (
                            <div style={{ fontSize: 12.25, color: "var(--text-secondary)", marginTop: 4 }}>
                              {h.text}
                            </div>
                          )}
                        </div>
                        <div style={{ display: "flex", alignItems: "center", gap: 8, flexShrink: 0 }}>
                          <button
                            type="button"
                            onClick={() => {
                              setName(h.name);
                              setEvent(h.event);
                              setScope(h.scope);
                              setText(h.text || "");
                            }}
                            style={{ padding: "3px 8px", fontSize: 11.5 }}
                          >
                            Edit
                          </button>
                          <button
                            type="button"
                            role="switch"
                            aria-checked={checked}
                            aria-label={`Toggle protocol hook ${h.name}`}
                            className="v2-switch"
                            onClick={() => {
                              setDisabledHooks((prev) => ({ ...prev, [`${h.scope}-${h.name}`]: checked }));
                              onToggleHook?.(h.name, h.scope, !checked);
                            }}
                          >
                            <span className="v2-switch-thumb" />
                          </button>
                          <button
                            type="button"
                            aria-label={`Delete protocol hook ${h.name}`}
                            onClick={() => onDeleteHook(h.name, h.scope)}
                            style={{ border: "none", background: "transparent", padding: 5, color: "var(--text-muted)" }}
                          >
                            <Trash2 size={14} />
                          </button>
                        </div>
                      </div>
                    );
                  })
                )}
              </div>

              <form
                className="card"
                onSubmit={handleAddHook}
                style={{ padding: 18, display: "flex", flexDirection: "column", gap: 12 }}
              >
                <strong style={{ fontSize: 13.5 }}>Create / Edit Protocol Hook</strong>
                <div style={{ display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: 12 }}>
                  <label style={{ display: "flex", flexDirection: "column", gap: 5 }}>
                    <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>Name</span>
                    <input
                      aria-label="Protocol hook name"
                      placeholder="e.g. facts-first"
                      value={name}
                      onChange={(e) => setName(e.target.value)}
                    />
                  </label>
                  <label style={{ display: "flex", flexDirection: "column", gap: 5 }}>
                    <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>Instructions</span>
                    <input
                      aria-label="Protocol hook instructions"
                      placeholder="e.g. Verify every claim against files or commands."
                      value={text}
                      onChange={(e) => setText(e.target.value)}
                    />
                  </label>
                </div>
                <div style={{ display: "flex", alignItems: "flex-end", justifyContent: "space-between", gap: 12, flexWrap: "wrap" }}>
                  <div style={{ display: "flex", gap: 12, flexWrap: "wrap" }}>
                    <div style={{ display: "flex", flexDirection: "column", gap: 5 }}>
                      <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>Scope</span>
                      <SelectMenu
                        ariaLabel="Protocol hook scope"
                        value={scope}
                        options={[
                          { value: "session", label: "session" },
                          { value: "project", label: "project" },
                          { value: "global", label: "global" },
                        ]}
                        onChange={setScope}
                        minWidth={128}
                      />
                    </div>
                    <div style={{ display: "flex", flexDirection: "column", gap: 5 }}>
                      <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>Event</span>
                      <SelectMenu
                        ariaLabel="Protocol hook event"
                        value={event}
                        options={[
                          { value: "on-start", label: "on-start" },
                          { value: "on-compact", label: "on-compact" },
                          { value: "pre-message", label: "pre-message" },
                          { value: "post-message", label: "post-message" },
                          { value: "pre-tool-call", label: "pre-tool-call" },
                          { value: "post-tool-call", label: "post-tool-call" },
                          { value: "pre-cron", label: "pre-cron" },
                          { value: "post-cron", label: "post-cron" },
                          { value: "pre-monitor", label: "pre-monitor" },
                          { value: "post-monitor", label: "post-monitor" },
                          { value: "pre-callback", label: "pre-callback" },
                          { value: "post-callback", label: "post-callback" },
                          { value: "pre-a2a-message", label: "pre-a2a-message" },
                          { value: "post-a2a-message", label: "post-a2a-message" },
                        ]}
                        onChange={setEvent}
                        minWidth={150}
                      />
                    </div>
                  </div>
                  <button type="submit" className="primary">
                    <Plus size={13} /> Save Protocol Hook
                  </button>
                </div>
              </form>
            </>
          )}

          {section === "Journal" && (
            <>
              <SectionHeading
                title="Journal Storage & Issue Trackers"
                subtitle="Configure SQLite/Postgres storage backend (CON-231) and external issue tracker sync (ADR 0028)."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Storage Backend</span>
                  <SelectMenu
                    ariaLabel="Journal Storage Backend"
                    value={settings?.journal?.backend ?? "sqlite"}
                    options={[
                      { value: "sqlite", label: "SQLite (.harness/journal.sqlite)" },
                      { value: "postgres", label: "PostgreSQL (CON-231)" },
                    ]}
                    minWidth={230}
                    onChange={(v) => onSaveCommsAdmin?.({ journal_backend: v })}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>External Issue Tracker</span>
                  <SelectMenu
                    ariaLabel="Journal Issue Tracker"
                    value={settings?.journal?.tracker ?? "none"}
                    options={[
                      { value: "none", label: "None (local journal only)" },
                      { value: "github", label: "GitHub Issues" },
                      { value: "clickup", label: "ClickUp" },
                      { value: "asana", label: "Asana" },
                      { value: "jira", label: "Atlassian Jira Cloud" },
                    ]}
                    minWidth={230}
                    onChange={(v) => onSaveCommsAdmin?.({ journal_tracker: v })}
                  />
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Tracker Place (owner/repo or workspace)</span>
                  <div style={{ display: "flex", gap: 6 }}>
                    <input
                      aria-label="Tracker Place"
                      placeholder="owner/repo"
                      value={trackerPlaceDraft}
                      onChange={(e) => setTrackerPlaceDraft(e.target.value)}
                      style={{ width: 180 }}
                    />
                    <button
                      type="button"
                      onClick={() => onSaveCommsAdmin?.({ journal_tracker_place: trackerPlaceDraft.trim(), journal_tracker_enabled: true })}
                    >
                      <Save size={12} /> Save
                    </button>
                  </div>
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Tracker API Token</span>
                  <div style={{ display: "flex", gap: 6 }}>
                    <input
                      type="password"
                      aria-label="Tracker API Token"
                      placeholder="ghp_… / token"
                      value={trackerTokenDraft}
                      onChange={(e) => setTrackerTokenDraft(e.target.value)}
                      style={{ width: 180 }}
                    />
                    <button
                      type="button"
                      aria-label="Save Tracker Token"
                      onClick={() => {
                        if (!trackerTokenDraft.trim()) return;
                        onSaveCommsAdmin?.({ journal_tracker_token: trackerTokenDraft.trim() });
                        setTrackerTokenDraft("");
                      }}
                    >
                      <Save size={12} /> Save
                    </button>
                  </div>
                </div>
                <StatRow label=".harness/journal.sqlite" value={settings?.journal?.has_sqlite ? "Present" : "Not present"} />
              </div>

              {/* SQLite <-> Postgres Migration (CON-231 / journal#2974) */}
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 8 }}>
                <strong style={{ fontSize: 13.5 }}>Migrate Journal Storage (SQLite ↔ Postgres)</strong>
                <div style={{ display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: 8 }}>
                  <input aria-label="Migrate Adapter" value={migrateAdapter} onChange={(e) => setMigrateAdapter(e.target.value)} placeholder="postgres" />
                  <input aria-label="Migrate URL" value={migrateUrl} onChange={(e) => setMigrateUrl(e.target.value)} placeholder="postgres://localhost:5432" />
                  <input aria-label="Migrate Database" value={migrateDb} onChange={(e) => setMigrateDb(e.target.value)} placeholder="harness" />
                  <input aria-label="Migrate User" value={migrateUser} onChange={(e) => setMigrateUser(e.target.value)} placeholder="postgres" />
                  <input type="password" aria-label="Migrate Password" value={migratePass} onChange={(e) => setMigratePass(e.target.value)} placeholder="password (optional)" />
                  <button
                    type="button"
                    className="primary"
                    aria-label="Migrate Journal Storage"
                    onClick={() =>
                      onMigrateJournal?.({
                        adapter: migrateAdapter.trim() || "postgres",
                        url: migrateUrl.trim(),
                        database: migrateDb.trim(),
                        user: migrateUser.trim(),
                        password: migratePass,
                      })
                    }
                  >
                    Migrate Storage
                  </button>
                </div>
              </div>
            </>
          )}

          {section === "Chats" && (
            <>
              <SectionHeading
                title="Conversations & Sessions"
                subtitle="Import/export .zip conversation archives (CON-171) and inspect live daemon windows."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                  <div>
                    <strong style={{ fontSize: 13.5 }}>Chat Archive (.zip)</strong>
                    <div style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 2 }}>
                      Import a conversation exported by multitool or Ultimatool into this project.
                    </div>
                  </div>
                  {onImportZip && (
                    <button type="button" className="primary" onClick={onImportZip} aria-label="Import Chat ZIP">
                      <Download size={12} /> Import .zip
                    </button>
                  )}
                </div>
                <StatRow label="Loaded Chats in Sidebar" value={chatsCount} />
                <StatRow label="Active Daemon Windows" value={settings?.chats?.daemon_windows} />
                <StatRow label="Currently Running Agents" value={settings?.chats?.daemon_busy} />
              </div>

              {/* Project Conversations Manager Table (journal#2974) */}
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 8 }}>
                <strong style={{ fontSize: 13.5 }}>Project Sessions ({chatsList.length})</strong>
                {chatsList.length === 0 ? (
                  <div style={{ fontSize: 12, color: "var(--text-muted)" }}>No saved conversations loaded yet.</div>
                ) : (
                  chatsList.map((c) => (
                    <div
                      key={c.id}
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        alignItems: "center",
                        gap: 8,
                        padding: "7px 0",
                        borderTop: "1px solid var(--border-subtle)",
                      }}
                    >
                      <div style={{ minWidth: 0 }}>
                        <div style={{ fontSize: 13, fontWeight: 600, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                          {c.title}
                        </div>
                        <div className="mono" style={{ fontSize: 11, color: "var(--text-muted)" }}>
                          {c.adapter} · {c.sessionId || c.id}
                        </div>
                      </div>
                      <div style={{ display: "flex", gap: 6, flexShrink: 0 }}>
                        {onOpenChatFromSettings && (
                          <button type="button" onClick={() => onOpenChatFromSettings(c.id)} style={{ padding: "3px 8px", fontSize: 11 }}>
                            Open
                          </button>
                        )}
                        {c.sessionId && onEditChatFromSettings && (
                          <button type="button" onClick={() => onEditChatFromSettings(c.id)} style={{ padding: "3px 8px", fontSize: 11 }}>
                            Edit
                          </button>
                        )}
                        {c.sessionId && onExportChatZipFromSettings && (
                          <button type="button" onClick={() => onExportChatZipFromSettings(c.id)} style={{ padding: "3px 8px", fontSize: 11 }}>
                            .zip
                          </button>
                        )}
                        {onDeleteChatSession && (
                          <button
                            type="button"
                            aria-label={`Delete session ${c.title}`}
                            onClick={() => onDeleteChatSession(c.id, c.sessionId)}
                            style={{ border: "none", background: "transparent", color: "var(--text-muted)", padding: 4 }}
                          >
                            <Trash2 size={13} />
                          </button>
                        )}
                      </div>
                    </div>
                  ))
                )}
              </div>
            </>
          )}

          {section === "Games" && (
            <>
              <SectionHeading
                title="Agent Arena & Games"
                subtitle="Enable or disable multi-agent games hosted by multitool-daemon (ADR 0029)."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 8 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "6px 0", borderBottom: "1px solid var(--border-subtle)" }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Enable Agent Games</span>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={Boolean(settings?.games?.enabled)}
                    aria-label="Toggle Agent Games"
                    className="v2-switch"
                    onClick={() => onSaveCommsAdmin?.({ games_enabled: !settings?.games?.enabled })}
                  >
                    <span className="v2-switch-thumb" />
                  </button>
                </div>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "6px 0" }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Texas Hold&apos;em Tables</span>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={settings?.games?.texas_holdem !== false}
                    aria-label="Toggle Texas Holdem"
                    className="v2-switch"
                    onClick={() => onSaveCommsAdmin?.({ games_texas_holdem: !(settings?.games?.texas_holdem !== false) })}
                  >
                    <span className="v2-switch-thumb" />
                  </button>
                </div>
              </div>
            </>
          )}

          {section === "Pipelines" && (
            <>
              <SectionHeading
                title="Pipelines, Verifier Gate & Monitors"
                subtitle="Manage PASM retention, Verifier Gate status, and live daemon-hosted monitors."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 8 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "6px 0", borderBottom: "1px solid var(--border-subtle)" }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Closed PASM Run Retention (days)</span>
                  <div style={{ display: "flex", gap: 6 }}>
                    <input
                      type="number"
                      aria-label="PASM Retention Days"
                      value={retentionDraft}
                      onChange={(e) => setRetentionDraft(e.target.value)}
                      style={{ width: 90 }}
                    />
                    <button
                      type="button"
                      onClick={() => onSaveCommsAdmin?.({ pipeline_retention_days: Number(retentionDraft) || 14 })}
                    >
                      <Save size={12} /> Save
                    </button>
                  </div>
                </div>
                <StatRow label="Step-Debug Windows" value={settings?.pipelines?.step_debug_windows} />
                <StatRow
                  label="Verifier Gate"
                  value={
                    settings?.pipelines?.verifier_gate?.active
                      ? `${settings.pipelines.verifier_gate.phase} (R${Math.max(1, settings.pipelines.verifier_gate.round)})`
                      : "Idle"
                  }
                />
              </div>
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 8 }}>
                <strong style={{ fontSize: 13.5 }}>Active Daemon Monitors ({monitors.length})</strong>
                {monitors.length === 0 ? (
                  <div style={{ fontSize: 12.5, color: "var(--text-muted)" }}>No active monitors running.</div>
                ) : (
                  monitors.map((m, idx) => (
                    <div key={m.id || idx} style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "7px 0", borderTop: "1px solid var(--border-subtle)" }}>
                      <div>
                        <span className="mono" style={{ fontWeight: 600, fontSize: 12.5 }}>{m.name || m.id}</span>
                        {m.description && <div style={{ fontSize: 11.5, color: "var(--text-muted)" }}>{m.description}</div>}
                      </div>
                      {m.id && onStopMonitor && (
                        <button type="button" className="danger" onClick={() => onStopMonitor(m.id!)}>
                          Stop
                        </button>
                      )}
                    </div>
                  ))
                )}
              </div>
            </>
          )}

          {section === "Team" && (
            <>
              <SectionHeading
                title="Team Collaboration (CON-225)"
                subtitle="Configure shared team remote and project team members in .harness/team.toml."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                  <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>Team Git Remote</span>
                  <div style={{ display: "flex", gap: 6 }}>
                    <input
                      aria-label="Team Remote URL"
                      placeholder="git@github.com:org/team.git"
                      value={teamRemoteDraft}
                      onChange={(e) => setTeamRemoteDraft(e.target.value)}
                      style={{ width: 240 }}
                    />
                    <button
                      type="button"
                      className="primary"
                      onClick={() => onManageTeam?.("set_remote", { remote: teamRemoteDraft.trim() })}
                    >
                      <Save size={12} /> Save
                    </button>
                  </div>
                </div>
              </div>
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 10 }}>
                <strong style={{ fontSize: 13.5 }}>Team Members ({settings?.team?.members?.length ?? 0})</strong>
                <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                  <input
                    aria-label="New team member name"
                    placeholder="member handle"
                    value={teamMemberDraft}
                    onChange={(e) => setTeamMemberDraft(e.target.value)}
                    style={{ flex: 1 }}
                  />
                  <label style={{ display: "inline-flex", alignItems: "center", gap: 5, fontSize: 12, color: "var(--text-secondary)" }}>
                    <input
                      type="checkbox"
                      checked={teamMemberAdmin}
                      onChange={(e) => setTeamMemberAdmin(e.target.checked)}
                    />
                    Admin
                  </label>
                  <button
                    type="button"
                    className="primary"
                    onClick={() => {
                      if (!teamMemberDraft.trim()) return;
                      onManageTeam?.("add_member", { name: teamMemberDraft.trim(), admin: teamMemberAdmin });
                      setTeamMemberDraft("");
                    }}
                  >
                    <Plus size={12} /> Add
                  </button>
                </div>
                {(settings?.team?.members ?? []).map((m) => (
                  <div key={m.name} style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "6px 0", borderTop: "1px solid var(--border-subtle)" }}>
                    <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                      <span className="mono" style={{ fontWeight: 600 }}>{m.name}</span>
                      {m.admin && <span className="pill emerald">admin</span>}
                    </div>
                    <button
                      type="button"
                      aria-label={`Remove team member ${m.name}`}
                      onClick={() => onManageTeam?.("remove_member", { name: m.name })}
                      style={{ border: "none", background: "transparent", color: "var(--text-muted)" }}
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                ))}
              </div>
            </>
          )}
        </div>
      </section>
    </main>
  );
}
