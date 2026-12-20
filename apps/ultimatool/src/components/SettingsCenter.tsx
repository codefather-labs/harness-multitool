import { useState, type FormEvent } from "react";
import {
  Activity,
  Bell,
  BookOpen,
  Bot,
  Cpu,
  Gamepad2,
  GitMerge,
  Layout,
  MessageSquare,
  Mic,
  Palette,
  Plus,
  RefreshCw,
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
  type DaemonStatus,
  type HookEventKind,
  type HookScope,
  type MessageHookItem,
  type OpenedProject,
  type SettingsDefaultsPatch,
  type SettingsSnapshot,
} from "../lib/ipc";
import type { ThemePreference } from "../lib/theme";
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
  "Profiles",
  "Theme",
  "Behaviour",
  "Journal",
  "Chats",
  "Games",
  "Pipelines",
] as const;

export type SettingsSection = (typeof SETTINGS_SECTIONS)[number];

const SETTINGS_GROUPS: Array<{ label: string; items: SettingsSection[] }> = [
  { label: "CORE", items: ["Provider", "Tools", "Policy", "Memory", "Router"] },
  { label: "INTERFACE", items: ["Frontend", "Callbacks", "Telegram", "Voice"] },
  { label: "WORKSPACE", items: ["Profiles", "Theme", "Behaviour", "Journal", "Chats", "Games", "Pipelines"] },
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
  Profiles: Users,
  Theme: Palette,
  Behaviour: Sliders,
  Journal: BookOpen,
  Chats: MessageSquare,
  Games: Gamepad2,
  Pipelines: GitMerge,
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
  onOpenProject: () => void;
  onToggleComputerStop?: (stop: boolean) => void;
  onSaveDefaults?: (patch: SettingsDefaultsPatch) => void;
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
  onOpenProject,
  onToggleComputerStop,
  onSaveDefaults,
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
      <section className="dot-canvas" style={{ flex: 1, padding: "28px 36px", overflowY: "auto" }}>
        <div style={{ maxWidth: 740, display: "flex", flexDirection: "column", gap: 18 }}>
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
              <div className="card" style={{ padding: 18, display: "flex", flexDirection: "column", gap: 4 }}>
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
            </>
            );
          })()}

          {section === "Tools" && (
            <>
              <SectionHeading
                title="Tools, MCP, Chrome Bridge & Computer Use"
                subtitle="Inspect built-in tool capabilities, cross-delegate MCP servers, Chrome extension, and native Computer Use."
              />
              <div className="card" style={{ padding: 18 }}>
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
                <div className="card" style={{ padding: 18 }}>
                  <strong style={{ fontSize: 13.5 }}>MCP Servers</strong>
                  <div style={{ display: "flex", flexWrap: "wrap", gap: 6, marginTop: 10 }}>
                    {settings?.tools?.mcp_servers?.map((srv) => (
                      <span key={srv} className="pill mono">{srv}</span>
                    ))}
                  </div>
                </div>
              )}
            </>
          )}

          {section === "Policy" && (
            <>
              <SectionHeading
                title="Execution Policy"
                subtitle="Guardrails governing plan-first behavior, output token limits, and per-run caps."
              />
              <div className="card" style={{ padding: 18 }}>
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
                <StatRow label="Max Output Tokens" value={settings?.policy?.max_tokens ?? 64000} />
                <StatRow label="Max Turns per Run" value={settings?.policy?.max_turns ?? "Unlimited"} />
                <StatRow
                  label="Max Cost (USD)"
                  value={settings?.policy?.max_cost_usd != null ? `$${settings.policy.max_cost_usd}` : "Unlimited"}
                />
              </div>
            </>
          )}

          {section === "Memory" && (
            <>
              <SectionHeading
                title="Context & Memory Limits"
                subtitle="Auto-compaction threshold and Knowledge Graph / Journal traversal bounds."
              />
              <div className="card" style={{ padding: 18 }}>
                <StatRow
                  label="Auto-Compact Threshold"
                  value={settings?.memory?.compact_at_tokens ?? "70% of context window"}
                />
                <StatRow label="Map Max Nodes (CON-114)" value={settings?.memory?.map_max_nodes ?? 200} />
                <StatRow label="Journal Search Max Linked (CON-118)" value={settings?.memory?.search_max_linked ?? 100} />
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
            </>
          )}

          {section === "Callbacks" && (
            <>
              <SectionHeading
                title="Project Callbacks"
                subtitle="Custom Rust callbacks in .harness/callbacks/<name>/ routed over each session's callback URL."
              />
              <div className="card" style={{ padding: 18 }}>
                {(settings?.callbacks?.project_callbacks?.length ?? 0) === 0 ? (
                  <div style={{ fontSize: 13, color: "var(--text-muted)" }}>
                    No custom project callbacks detected{activeProject ? ` in ${activeProject.name}` : ""}.
                  </div>
                ) : (
                  <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
                    {settings?.callbacks?.project_callbacks?.map((cb) => (
                      <span key={cb} className="pill mono">{cb}</span>
                    ))}
                  </div>
                )}
              </div>
            </>
          )}

          {section === "Telegram" && (
            <>
              <SectionHeading
                title="Telegram & Failover Mesh"
                subtitle="Master-Slave fan-out hub role, connected peers, and bound conversations."
              />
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
                subtitle="Speech-to-text provider used for Telegram voice notes and voice triggers."
              />
              <div className="card" style={{ padding: 18 }}>
                <StatRow label="Configured" value={settings?.voice?.configured ? "Yes" : "Not configured"} />
                <StatRow label="Provider" value={settings?.voice?.provider} />
                <StatRow label="Model" value={settings?.voice?.model} />
              </div>
            </>
          )}

          {section === "Profiles" && (
            <>
              <SectionHeading
                title="Multitool Profiles"
                subtitle="Isolated provider credentials and preferences managed by multitool."
              />
              <div className="card" style={{ padding: 18, display: "flex", flexWrap: "wrap", gap: 8 }}>
                {(settings?.profiles ?? ["default"]).map((p) => (
                  <span key={p} className="pill mono">{p}</span>
                ))}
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
                subtitle="Message Hooks & Protocols — Configure pre/post message hooks and agent execution protocols."
              />

              {/* Add Message Hook Card */}
              <form
                onSubmit={handleAddHook}
                className="card"
                style={{ padding: 18, display: "flex", flexDirection: "column", gap: 14 }}
              >
                <strong style={{ fontSize: 13.5 }}>Add Message Hook</strong>
                <div style={{ display: "grid", gridTemplateColumns: "1fr 1.6fr", gap: 12 }}>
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
                          { value: "pre-message", label: "pre-message" },
                          { value: "post-message", label: "post-message" },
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
                    const checked = !disabledHooks[key];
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
                            onClick={() => setDisabledHooks((prev) => ({ ...prev, [key]: checked }))}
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
                      <div style={{ display: "flex", gap: 6, flexShrink: 0 }}>
                        <span className="pill">protocol</span>
                        {p.source && <span className="pill">{p.source}</span>}
                      </div>
                    </div>
                  ))
                )}
              </div>
            </>
          )}

          {section === "Journal" && (
            <>
              <SectionHeading
                title="Journal Storage & Adapters"
                subtitle="Pluggable SQLite and external issue-tracker storage configuration."
              />
              <div className="card" style={{ padding: 18 }}>
                <StatRow label="Storage Backend" value={settings?.journal?.backend ?? "sqlite"} />
                <StatRow label=".harness/journal.sqlite" value={settings?.journal?.has_sqlite ? "Present" : "Not present"} />
                <StatRow label=".harness/journal.toml" value={settings?.journal?.has_config ? "Present" : "Default"} />
              </div>
            </>
          )}

          {section === "Chats" && (
            <>
              <SectionHeading
                title="Conversations & Sessions"
                subtitle="Loaded workspace conversations and live daemon window telemetry."
              />
              <div className="card" style={{ padding: 18 }}>
                <StatRow label="Loaded Chats in Sidebar" value={chatsCount} />
                <StatRow label="Active Daemon Windows" value={settings?.chats?.daemon_windows} />
                <StatRow label="Currently Running Agents" value={settings?.chats?.daemon_busy} />
              </div>
            </>
          )}

          {section === "Games" && (
            <>
              <SectionHeading
                title="Agent Arena & Games"
                subtitle="Multi-agent games hosted by multitool-daemon over MCP game tools."
              />
              <div className="card" style={{ padding: 18, fontSize: 13, color: "var(--text-secondary)" }}>
                Multi-agent games (e.g. Texas Hold&apos;em) are hosted by <code>multitool-daemon</code> when agents join a table via MCP game tools.
              </div>
            </>
          )}

          {section === "Pipelines" && (
            <>
              <SectionHeading
                title="Pipelines, Verifier Gate & Monitors"
                subtitle="Active Plan/Debug pipelines, A2A verifier gate status, and daemon-hosted monitors."
              />
              <div className="card" style={{ padding: 18 }}>
                <StatRow label="Step-Debug Windows" value={settings?.pipelines?.step_debug_windows} />
                <StatRow
                  label="Verifier Gate"
                  value={
                    settings?.pipelines?.verifier_gate?.active
                      ? `${settings.pipelines.verifier_gate.phase} (R${Math.max(1, settings.pipelines.verifier_gate.round)})`
                      : "Idle"
                  }
                />
                <StatRow label="Active Daemon Monitors" value={monitors.length} />
              </div>
            </>
          )}
        </div>
      </section>
    </main>
  );
}
