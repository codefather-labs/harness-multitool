import { useState, type FormEvent } from "react";
import { Plus, Trash2 } from "lucide-react";
import type {
  DaemonStatus,
  HookEventKind,
  HookScope,
  MessageHookItem,
  OpenedProject,
} from "../lib/ipc";
import type { ThemePreference } from "../lib/theme";

const SECTIONS = ["General", "Theme", "Message Hooks", "Project (.harness)", "Daemon"] as const;
type Section = (typeof SECTIONS)[number];

interface Props {
  themePreference: ThemePreference;
  onThemeChange: (pref: ThemePreference) => void;
  daemon: DaemonStatus;
  activeProject: OpenedProject | null;
  hooks: MessageHookItem[];
  onCreateHook: (hook: MessageHookItem) => void;
  onDeleteHook: (name: string, scope: HookScope) => void;
  onOpenProject: () => void;
}

export function SettingsCenter({
  themePreference,
  onThemeChange,
  daemon,
  activeProject,
  hooks,
  onCreateHook,
  onDeleteHook,
  onOpenProject,
}: Props) {
  const [section, setSection] = useState<Section>("General");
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

  return (
    <main style={{ flex: 1, display: "flex", minHeight: 0, overflow: "hidden" }}>
      <aside
        style={{
          width: 220,
          borderRight: "1px solid var(--border-subtle)",
          background: "var(--bg-surface)",
          padding: 12,
          display: "flex",
          flexDirection: "column",
          gap: 4,
        }}
      >
        <div style={{ fontSize: 11, fontWeight: 700, color: "var(--text-muted)", padding: "4px 8px", textTransform: "uppercase" }}>
          Settings
        </div>
        {SECTIONS.map((s) => (
          <button
            key={s}
            onClick={() => setSection(s)}
            className={section === s ? "primary" : ""}
            style={{ justifyContent: "flex-start" }}
          >
            {s}
          </button>
        ))}
      </aside>

      <section style={{ flex: 1, padding: 24, overflowY: "auto", maxWidth: 720 }}>
        {section === "General" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Harness Ultimatool</h2>
            <p style={{ margin: 0, color: "var(--text-secondary)" }}>
              Native desktop workspace for AI coding agents. Connects to any local folder or <code>.harness</code> project on demand via <strong>Open Project</strong>.
            </p>
            <div className="card" style={{ padding: 14, display: "flex", justifyContent: "space-between", alignItems: "center" }}>
              <div>
                <strong>Active Project</strong>
                <div style={{ fontSize: 12.5, color: "var(--text-muted)" }}>
                  {activeProject ? activeProject.root : "No project attached"}
                </div>
              </div>
              <button onClick={onOpenProject}>Open Project…</button>
            </div>
          </div>
        )}

        {section === "Theme" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Appearance</h2>
            <div style={{ display: "flex", gap: 8 }}>
              {(["dark", "light", "system"] as ThemePreference[]).map((pref) => (
                <button
                  key={pref}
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

        {section === "Message Hooks" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Behavioral Message Hooks</h2>
            <form onSubmit={handleAddHook} className="card" style={{ padding: 14, display: "flex", flexDirection: "column", gap: 8 }}>
              <div style={{ display: "flex", gap: 8 }}>
                <input
                  aria-label="New hook name"
                  placeholder="Hook name"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  style={{ flex: 1 }}
                />
                <select aria-label="Hook scope" value={scope} onChange={(e) => setScope(e.target.value as HookScope)}>
                  <option value="session">session</option>
                  <option value="project">project</option>
                  <option value="global">global</option>
                </select>
                <select aria-label="Hook event" value={event} onChange={(e) => setEvent(e.target.value as HookEventKind)}>
                  <option value="pre-message">pre-message</option>
                  <option value="post-message">post-message</option>
                </select>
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
                    <button aria-label={`Delete hook ${h.name}`} onClick={() => onDeleteHook(h.name, h.scope)}>
                      <Trash2 size={13} />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        {section === "Project (.harness)" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <h2 style={{ margin: 0 }}>Shared .harness Contract</h2>
            <p style={{ margin: 0, color: "var(--text-secondary)" }}>
              Both <code>multitool</code> CLI and <strong>Harness Ultimatool</strong> share the same <code>.harness/</code> directory contract (journal, mind maps, flowcharts, hooks, protocols). Ultimatool never scans your disk automatically — open any folder explicitly.
            </p>
            {activeProject ? (
              <div className="card" style={{ padding: 14, display: "flex", flexDirection: "column", gap: 6 }}>
                <strong>{activeProject.name}</strong>
                <span className="mono" style={{ fontSize: 12, color: "var(--text-muted)" }}>{activeProject.root}</span>
                <div>.harness folder: {activeProject.has_harness ? "Detected" : "Not present"}</div>
                <div>Journal: {activeProject.has_journal ? "Present" : "Not present"}</div>
                <div>Hooks: {activeProject.has_hooks ? "Present" : "Not present"}</div>
                <div>Protocols: {activeProject.has_protocols ? "Present" : "Not present"}</div>
              </div>
            ) : (
              <button className="primary" onClick={onOpenProject} style={{ alignSelf: "flex-start" }}>
                Open Project…
              </button>
            )}
          </div>
        )}

        {section === "Daemon" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <h2 style={{ margin: 0 }}>Local Harness Daemon</h2>
            <div className="card" style={{ padding: 14 }}>
              <div>Status: <strong>{daemon.connected ? "Connected" : "Offline"}</strong></div>
              {daemon.address && <div className="mono" style={{ fontSize: 12, marginTop: 4 }}>{daemon.address}</div>}
            </div>
          </div>
        )}
      </section>
    </main>
  );
}
