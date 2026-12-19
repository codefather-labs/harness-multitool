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
import type {
  AuthorizedAdapter,
  DaemonStatus,
  HookEventKind,
  HookScope,
  MessageHookItem,
  OpenedProject,
  SettingsSnapshot,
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

type Section = (typeof SETTINGS_SECTIONS)[number];

const SECTION_ICONS: Record<Section, typeof Cpu> = {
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
  onRefresh: () => void;
  onCreateHook: (hook: MessageHookItem) => void;
  onDeleteHook: (name: string, scope: HookScope) => void;
  onOpenProject: () => void;
}

function StatRow({ label, value }: { label: string; value: string | number | null | undefined }) {
  return (
    <div
      style={{
        display: "flex",
        justifyContent: "space-between",
        alignItems: "center",
        padding: "8px 0",
        borderBottom: "1px solid var(--border-subtle)",
        gap: 12,
      }}
    >
      <span style={{ color: "var(--text-secondary)", fontSize: 13 }}>{label}</span>
      <span className="mono" style={{ fontSize: 12.5, fontWeight: 600 }}>
        {value === undefined || value === null || value === "" ? "—" : String(value)}
      </span>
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
  onRefresh,
  onCreateHook,
  onDeleteHook,
  onOpenProject,
}: Props) {
  const [section, setSection] = useState<Section>("Provider");
  const [name, setName] = useState("");
  const [scope, setScope] = useState<HookScope>("project");
  const [event, setEvent] = useState<HookEventKind>("pre-message");
  const [text, setText] = useState("");

  const handleAddHook = (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim() || !text.trim()) return;
    onCreateHook({ name: name.trim(), scope, event, text: text.trim(), enabled: true });
    setName("");
    setText("");
  };

  const telegramLive = (settings?.telegram?.live ?? {}) as Record<string, unknown>;
  const chromeLive = (settings?.tools?.chrome ?? {}) as Record<string, unknown>;
  const protocols = settings?.behaviour?.protocols ?? [];
  const monitors = settings?.pipelines?.monitors ?? [];

  return (
    <main style={{ flex: 1, display: "flex", minHeight: 0, overflow: "hidden" }}>
      {/* Full 16-section multitool Settings sidebar */}
      <aside
        style={{
          width: 224,
          minWidth: 224,
          borderRight: "1px solid var(--border-subtle)",
          background: "var(--bg-surface)",
          padding: 12,
          display: "flex",
          flexDirection: "column",
          gap: 3,
          overflowY: "auto",
        }}
      >
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            fontSize: 11,
            fontWeight: 700,
            color: "var(--text-muted)",
            padding: "4px 8px 6px",
            textTransform: "uppercase",
            letterSpacing: "0.06em",
          }}
        >
          <span>Settings</span>
          <button
            type="button"
            onClick={onRefresh}
            title="Refresh live daemon & config state"
            aria-label="Refresh settings"
            style={{ border: "none", background: "transparent", padding: 3, color: "var(--text-muted)" }}
          >
            <RefreshCw size={12} />
          </button>
        </div>
        {SETTINGS_SECTIONS.map((s) => {
          const Icon = SECTION_ICONS[s];
          const active = section === s;
          return (
            <button
              key={s}
              type="button"
              onClick={() => setSection(s)}
              className={active ? "primary" : ""}
              style={{
                justifyContent: "flex-start",
                border: active ? undefined : "1px solid transparent",
                background: active ? undefined : "transparent",
                padding: "7px 10px",
              }}
            >
              <Icon size={14} style={{ flexShrink: 0, opacity: active ? 1 : 0.75 }} />
              <span>{s}</span>
            </button>
          );
        })}
      </aside>

      <section style={{ flex: 1, padding: 24, overflowY: "auto", maxWidth: 780 }}>
        {section === "Provider" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Provider &amp; Models</h2>
            <div className="card" style={{ padding: 16 }}>
              <StatRow label="Default Provider" value={settings?.provider?.provider ?? "—"} />
              <StatRow label="Default Model" value={settings?.provider?.model ?? "—"} />
              <StatRow label="Harness Prompt Load" value={settings?.provider?.prompt_load ?? "medium"} />
              <StatRow label="Config File" value={settings?.config_path ?? "default"} />
            </div>
            <div className="card" style={{ padding: 16, display: "flex", flexDirection: "column", gap: 8 }}>
              <strong>Authorized Adapters ({authorizedAdapters.length})</strong>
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
                      padding: "6px 0",
                      borderBottom: "1px solid var(--border-subtle)",
                    }}
                  >
                    <span className="mono" style={{ fontWeight: 600 }}>{a.adapter}</span>
                    <span style={{ fontSize: 12, color: "var(--text-muted)" }}>
                      {a.models.length > 0 ? `${a.models.length} models` : "ready (dynamic models)"}
                    </span>
                  </div>
                ))
              )}
            </div>
          </div>
        )}

        {section === "Tools" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Tools, MCP &amp; Chrome Bridge</h2>
            <div className="card" style={{ padding: 16 }}>
              <StatRow
                label="Chrome Extension Bridge"
                value={chromeLive.connected === true ? "Connected" : "Disconnected"}
              />
              <StatRow
                label="Enabled Built-in Tools"
                value={settings?.tools?.enabled?.length ?? 0}
              />
              <StatRow
                label="Configured MCP Servers"
                value={settings?.tools?.mcp_servers?.length ?? 0}
              />
            </div>
            {(settings?.tools?.mcp_servers?.length ?? 0) > 0 && (
              <div className="card" style={{ padding: 16 }}>
                <strong>MCP Servers</strong>
                <div style={{ display: "flex", flexWrap: "wrap", gap: 6, marginTop: 10 }}>
                  {settings?.tools?.mcp_servers?.map((srv) => (
                    <span key={srv} className="pill mono">{srv}</span>
                  ))}
                </div>
              </div>
            )}
          </div>
        )}

        {section === "Policy" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Execution Policy</h2>
            <div className="card" style={{ padding: 16 }}>
              <StatRow label="Plan First Guard" value={settings?.policy?.plan_first ?? "remind"} />
              <StatRow label="Max Output Tokens" value={settings?.policy?.max_tokens ?? 64000} />
              <StatRow label="Max Turns per Run" value={settings?.policy?.max_turns ?? "Unlimited"} />
              <StatRow
                label="Max Cost (USD)"
                value={settings?.policy?.max_cost_usd != null ? `$${settings.policy.max_cost_usd}` : "Unlimited"}
              />
            </div>
          </div>
        )}

        {section === "Memory" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Context &amp; Memory Limits</h2>
            <div className="card" style={{ padding: 16 }}>
              <StatRow
                label="Auto-Compact Threshold"
                value={settings?.memory?.compact_at_tokens ?? "70% of context window"}
              />
              <StatRow label="Map Max Nodes (CON-114)" value={settings?.memory?.map_max_nodes ?? 200} />
              <StatRow label="Journal Search Max Linked (CON-118)" value={settings?.memory?.search_max_linked ?? 100} />
            </div>
          </div>
        )}

        {section === "Router" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Local Daemon &amp; Router</h2>
            <div className="card" style={{ padding: 16 }}>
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
          </div>
        )}

        {section === "Frontend" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Desktop Frontend &amp; Project</h2>
            <p style={{ margin: 0, color: "var(--text-secondary)" }}>
              Harness Ultimatool shares the exact <code>.harness/</code> contract with <code>multitool</code> CLI. Local folders are opened only on explicit user action.
            </p>
            <div className="card" style={{ padding: 16, display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12 }}>
              <div>
                <strong>Active Project</strong>
                <div className="mono" style={{ fontSize: 12, color: "var(--text-muted)", marginTop: 4 }}>
                  {activeProject ? activeProject.root : "No project attached"}
                </div>
              </div>
              <button type="button" onClick={onOpenProject}>Open Project…</button>
            </div>
          </div>
        )}

        {section === "Callbacks" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Project Callbacks</h2>
            <p style={{ margin: 0, color: "var(--text-secondary)" }}>
              Custom Rust callbacks live in <code>.harness/callbacks/&lt;name&gt;/</code> and route into active sessions over the daemon callback URL.
            </p>
            <div className="card" style={{ padding: 16 }}>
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
          </div>
        )}

        {section === "Telegram" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Telegram &amp; Failover Mesh</h2>
            <div className="card" style={{ padding: 16 }}>
              <StatRow label="Telegram Enabled" value={telegramLive.on === true ? "Yes" : "No"} />
              <StatRow label="Mesh Role" value={String(telegramLive.role ?? "—")} />
              <StatRow label="Node Name" value={String(telegramLive.node ?? "—")} />
              <StatRow label="Connected Peers" value={telegramLive.peers as number | undefined} />
              <StatRow label="Bound Conversations" value={telegramLive.bound as number | undefined} />
              <StatRow label="Delivered Messages" value={telegramLive.delivered as number | undefined} />
              <StatRow label="Hub Port" value={telegramLive.hub_port as number | undefined} />
            </div>
          </div>
        )}

        {section === "Voice" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Voice Transcription</h2>
            <div className="card" style={{ padding: 16 }}>
              <StatRow label="Configured" value={settings?.voice?.configured ? "Yes" : "Not configured"} />
              <StatRow label="Provider" value={settings?.voice?.provider} />
              <StatRow label="Model" value={settings?.voice?.model} />
            </div>
          </div>
        )}

        {section === "Profiles" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Multitool Profiles</h2>
            <div className="card" style={{ padding: 16, display: "flex", flexWrap: "wrap", gap: 8 }}>
              {(settings?.profiles ?? ["default"]).map((p) => (
                <span key={p} className="pill mono">{p}</span>
              ))}
            </div>
          </div>
        )}

        {section === "Theme" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Appearance</h2>
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
              {(["dark", "light", "system"] as ThemePreference[]).map((pref) => (
                <button
                  key={pref}
                  type="button"
                  className={themePreference === pref ? "primary" : ""}
                  onClick={() => onThemeChange(pref)}
                  style={{ textTransform: "capitalize" }}
                >
                  {pref === "dark" ? "Dark (Obsidian Starlight)" : pref === "light" ? "Light (Daylight Alabaster)" : "System"}
                </button>
              ))}
            </div>
          </div>
        )}

        {section === "Behaviour" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 18 }}>
            <h2 style={{ margin: 0 }}>Behaviour: Message Hooks &amp; Protocols</h2>
            <form onSubmit={handleAddHook} className="card" style={{ padding: 16, display: "flex", flexDirection: "column", gap: 10 }}>
              <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
                <input
                  aria-label="New hook name"
                  placeholder="Hook name"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  style={{ flex: 1, minWidth: 180 }}
                />
                <SelectMenu
                  ariaLabel="Hook scope"
                  value={scope}
                  options={[
                    { value: "session", label: "session" },
                    { value: "project", label: "project" },
                    { value: "global", label: "global" },
                  ]}
                  onChange={setScope}
                  minWidth={120}
                />
                <SelectMenu
                  ariaLabel="Hook event"
                  value={event}
                  options={[
                    { value: "pre-message", label: "pre-message" },
                    { value: "post-message", label: "post-message" },
                  ]}
                  onChange={setEvent}
                  minWidth={145}
                />
              </div>
              <input
                aria-label="New hook instruction"
                placeholder="Instruction or protocol note…"
                value={text}
                onChange={(e) => setText(e.target.value)}
              />
              <div>
                <button type="submit" className="primary">
                  <Plus size={13} /> Add Hook
                </button>
              </div>
            </form>

            {hooks.length === 0 ? (
              <div style={{ color: "var(--text-muted)", fontSize: 13 }}>No message hooks configured yet.</div>
            ) : (
              <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                {hooks.map((h) => (
                  <div
                    key={`${h.scope}-${h.name}`}
                    className="card"
                    style={{ padding: 12, display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}
                  >
                    <div>
                      <strong>{h.name}</strong> <span className="pill">{h.scope}</span> <span className="pill">{h.event}</span>
                      {h.text && <div style={{ fontSize: 12.5, color: "var(--text-secondary)", marginTop: 4 }}>{h.text}</div>}
                    </div>
                    <button type="button" aria-label={`Delete hook ${h.name}`} onClick={() => onDeleteHook(h.name, h.scope)}>
                      <Trash2 size={13} />
                    </button>
                  </div>
                ))}
              </div>
            )}

            <div className="card" style={{ padding: 16 }}>
              <strong>Available Protocols ({protocols.length})</strong>
              {protocols.length === 0 ? (
                <div style={{ fontSize: 12.5, color: "var(--text-muted)", marginTop: 6 }}>
                  No custom protocols found in this project.
                </div>
              ) : (
                <div style={{ display: "flex", flexDirection: "column", gap: 6, marginTop: 10 }}>
                  {protocols.map((p, idx) => (
                    <div key={`${p.name}-${idx}`} style={{ fontSize: 12.5 }}>
                      <strong className="mono">{p.name}</strong>{" "}
                      {p.source && <span className="pill">{p.source}</span>}
                      {p.summary && <div style={{ color: "var(--text-secondary)", marginTop: 2 }}>{p.summary}</div>}
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}

        {section === "Journal" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Journal Storage &amp; Adapters</h2>
            <div className="card" style={{ padding: 16 }}>
              <StatRow label="Storage Backend" value={settings?.journal?.backend ?? "sqlite"} />
              <StatRow label=".harness/journal.sqlite" value={settings?.journal?.has_sqlite ? "Present" : "Not present"} />
              <StatRow label=".harness/journal.toml" value={settings?.journal?.has_config ? "Present" : "Default"} />
            </div>
          </div>
        )}

        {section === "Chats" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Conversations &amp; Sessions</h2>
            <div className="card" style={{ padding: 16 }}>
              <StatRow label="Loaded Chats in Sidebar" value={chatsCount} />
              <StatRow label="Active Daemon Windows" value={settings?.chats?.daemon_windows} />
              <StatRow label="Currently Running Agents" value={settings?.chats?.daemon_busy} />
            </div>
          </div>
        )}

        {section === "Games" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Agent Arena &amp; Games</h2>
            <div className="card" style={{ padding: 16, fontSize: 13, color: "var(--text-secondary)" }}>
              Multi-agent games (e.g. Texas Hold&apos;em) are hosted by <code>multitool-daemon</code> when agents join a table via MCP game tools.
            </div>
          </div>
        )}

        {section === "Pipelines" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Pipelines, Verifier Gate &amp; Monitors</h2>
            <div className="card" style={{ padding: 16 }}>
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
          </div>
        )}
      </section>
    </main>
  );
}
