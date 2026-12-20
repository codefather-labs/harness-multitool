import { memo, useState } from "react";
import {
  Activity,
  AlertCircle,
  Bell,
  Bot,
  Brain,
  Check,
  CheckCircle2,
  CheckSquare,
  ChevronDown,
  ChevronRight,
  Copy,
  FileCode,
  FileDown,
  GitBranch,
  Globe,
  Loader2,
  Mic,
  Minimize2,
  Monitor,
  Network,
  Search,
  Send,
  ShieldAlert,
  Square,
  Terminal,
  Wrench,
  XCircle,
} from "lucide-react";
import type { BridgeContext, ChatMessage } from "../lib/ipc";
import { InlineMapCard } from "./InlineMapCard";

function pickToolIcon(name: string) {
  const n = name.toLowerCase();
  if (n.includes("command") || n.includes("shell") || n.includes("bash")) {
    return <Terminal size={13} color="var(--accent-amber)" style={{ flexShrink: 0 }} />;
  }
  if (n.includes("read") || n.includes("edit") || n.includes("write") || n.includes("file")) {
    return <FileCode size={13} color="var(--accent-cyan)" style={{ flexShrink: 0 }} />;
  }
  if (n.includes("search") || n.includes("grep") || n.includes("journal")) {
    return <Search size={13} color="var(--accent-cyan)" style={{ flexShrink: 0 }} />;
  }
  if (n.includes("chrome") || n.includes("web") || n.includes("fetch")) {
    return <Globe size={13} color="var(--accent-blue)" style={{ flexShrink: 0 }} />;
  }
  if (n.startsWith("computer_") || n.includes("computer_")) {
    return <Monitor size={13} color="var(--accent-indigo-bright)" style={{ flexShrink: 0 }} />;
  }
  if (n.includes("flowchart")) {
    return <GitBranch size={13} color="var(--accent-emerald)" style={{ flexShrink: 0 }} />;
  }
  if (n.includes("mindmap") || n.includes("map_")) {
    return <Network size={13} color="var(--accent-violet)" style={{ flexShrink: 0 }} />;
  }
  return <Wrench size={13} color="var(--accent-amber)" style={{ flexShrink: 0 }} />;
}

export const ToolCallCard = memo(function ToolCallCard({
  msg,
  ctx,
  showInlineMap = true,
  mapRevision = 1,
  onOpenDashboardTab,
}: {
  msg: ChatMessage;
  ctx?: BridgeContext | null;
  showInlineMap?: boolean;
  mapRevision?: number;
  onOpenDashboardTab?: (tab: "mindmaps" | "flowcharts") => void;
}) {
  const [open, setOpen] = useState(false);
  const status = msg.status ?? "done";
  const toolName = msg.meta || "tool";
  const hasDetails = Boolean(msg.input || msg.output || msg.decidedBy);

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
      <div className={`tool-card status-${status}`} data-testid="tool-call-card">
        <button
          type="button"
          className="tool-card-head"
          onClick={() => hasDetails && setOpen((v) => !v)}
          aria-expanded={open}
          aria-label={`Tool call ${toolName}`}
        >
          {status === "running" ? (
            <Loader2 size={13} color="var(--accent-indigo-bright)" className="spin" style={{ flexShrink: 0 }} />
          ) : status === "error" || status === "denied" ? (
            <XCircle size={13} color="var(--accent-crimson)" style={{ flexShrink: 0 }} />
          ) : (
            <CheckCircle2 size={13} color="var(--accent-emerald)" style={{ flexShrink: 0 }} />
          )}
          {pickToolIcon(toolName)}
          <strong className="mono" style={{ flexShrink: 0 }}>{toolName}</strong>
          <span
            className={`pill ${status === "done" ? "emerald" : status === "error" || status === "denied" ? "crimson" : "indigo"}`}
            style={{ fontSize: 10, padding: "1px 6px", flexShrink: 0 }}
          >
            {status === "done" ? "Done" : status === "running" ? "Running" : status === "denied" ? "Denied" : "Error"}
          </span>
          {msg.text && (
            <span
              className="mono"
              style={{
                color: "var(--text-muted)",
                fontSize: 11.5,
                overflow: "hidden",
                textOverflow: "ellipsis",
                whiteSpace: "nowrap",
                flex: 1,
              }}
              title={msg.text}
            >
              {msg.text}
            </span>
          )}
          {msg.mapTab && onOpenDashboardTab && (
            <span
              role="button"
              tabIndex={0}
              className="pill indigo"
              style={{ fontSize: 10.5, padding: "2px 8px", marginLeft: "auto", cursor: "pointer" }}
              onClick={(e) => {
                e.stopPropagation();
                onOpenDashboardTab(msg.mapTab!);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.stopPropagation();
                  onOpenDashboardTab(msg.mapTab!);
                }
              }}
            >
              Open {msg.mapTab === "flowcharts" ? "Flowchart" : "Mind map"}
              {msg.mapId ? ` #${msg.mapId}` : ""} ↗
            </span>
          )}
          {msg.decidedBy && (
            <span className="pill" style={{ fontSize: 10, padding: "1px 6px" }}>
              {msg.decidedBy}
            </span>
          )}
          {hasDetails && (
            <span style={{ color: "var(--text-muted)", marginLeft: msg.mapTab ? 4 : "auto", display: "inline-flex" }}>
              {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
            </span>
          )}
        </button>

        {open && hasDetails && (
          <div className="tool-card-body">
            {msg.input && (
              <div>
                <div style={{ fontSize: 10.5, fontWeight: 700, color: "var(--text-muted)", textTransform: "uppercase", marginBottom: 4 }}>
                  Arguments
                </div>
                <pre className="tool-card-pre mono">{msg.input}</pre>
              </div>
            )}
            {msg.output && (
              <div>
                <div
                  style={{
                    fontSize: 10.5,
                    fontWeight: 700,
                    color: status === "error" || status === "denied" ? "var(--accent-crimson)" : "var(--text-muted)",
                    textTransform: "uppercase",
                    marginBottom: 4,
                  }}
                >
                  {status === "denied" ? "Blocked Reason" : status === "error" ? "Error Output" : "Output"}
                </div>
                <pre className="tool-card-pre mono">{msg.output}</pre>
              </div>
            )}
          </div>
        )}
      </div>

      {ctx && showInlineMap && msg.mapId && msg.mapTab && (
        <InlineMapCard
          ctx={ctx}
          mapId={msg.mapId}
          mapTab={msg.mapTab}
          revision={mapRevision}
          fallbackTitle={msg.text}
          onOpenDashboardTab={onOpenDashboardTab}
        />
      )}
    </div>
  );
});

export const HookCard = memo(function HookCard({ msg }: { msg: ChatMessage }) {
  const [open, setOpen] = useState(false);
  const outcome = msg.outcome || "reminder";
  const isBlocked = outcome === "blocked" || outcome === "failed";

  return (
    <div
      className="hook-card"
      data-testid="hook-card"
      style={isBlocked ? { borderLeftColor: "var(--accent-crimson)" } : undefined}
    >
      <button
        type="button"
        className="hook-card-head"
        onClick={() => msg.text && setOpen((v) => !v)}
        aria-expanded={open}
      >
        <ShieldAlert
          size={13}
          color={isBlocked ? "var(--accent-crimson)" : "var(--accent-amber)"}
          style={{ flexShrink: 0 }}
        />
        <span
          className="pill"
          style={{
            fontSize: 10,
            fontWeight: 700,
            padding: "1px 6px",
            textTransform: "uppercase",
            borderColor: isBlocked ? "var(--accent-crimson)" : "var(--accent-amber-border)",
            color: isBlocked ? "var(--accent-crimson)" : "var(--accent-amber)",
          }}
        >
          HOOK
        </span>
        <strong className="mono" style={{ flexShrink: 0 }}>{msg.meta || "hook"}</strong>
        {msg.point && <span style={{ fontSize: 11, color: "var(--text-muted)", flexShrink: 0 }}>· {msg.point}</span>}
        {!open && msg.text && (
          <span
            style={{
              fontSize: 12,
              color: "var(--text-secondary)",
              overflow: "hidden",
              textOverflow: "ellipsis",
              whiteSpace: "nowrap",
              flex: 1,
              minWidth: 0,
            }}
          >
            {msg.text.replace(/\s+/g, " ").trim()}
          </span>
        )}
        <span className="pill" style={{ fontSize: 10, padding: "1px 6px", marginLeft: !open && msg.text ? 0 : "auto", flexShrink: 0 }}>
          {outcome}
        </span>
        {msg.text && (
          <span style={{ color: "var(--text-muted)", display: "inline-flex" }}>
            {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
          </span>
        )}
      </button>
      {open && msg.text && (
        <div
          style={{
            borderTop: "1px solid var(--border-subtle)",
            padding: "8px 12px",
            fontSize: 12,
            color: "var(--text-secondary)",
            whiteSpace: "pre-wrap",
          }}
        >
          {msg.text}
        </div>
      )}
    </div>
  );
});

const CALLBACK_META: Record<string, { badge: string; Icon: typeof Bell; color: string }> = {
  callback: { badge: "CALLBACK", Icon: Bell, color: "var(--accent-cyan)" },
  monitor: { badge: "MONITOR", Icon: Activity, color: "var(--accent-cyan)" },
  agent: { badge: "AGENT", Icon: Bot, color: "var(--accent-violet)" },
  telegram: { badge: "TELEGRAM", Icon: Send, color: "var(--accent-blue)" },
  voice: { badge: "VOICE", Icon: Mic, color: "var(--accent-blue)" },
  pipeline: { badge: "PIPELINE", Icon: GitBranch, color: "var(--accent-amber)" },
  notice: { badge: "NOTICE", Icon: Bell, color: "var(--text-secondary)" },
  verification_pass: { badge: "VERIFIED", Icon: CheckCircle2, color: "var(--accent-emerald)" },
  compaction: { badge: "COMPACTED", Icon: Minimize2, color: "var(--accent-emerald)" },
  error: { badge: "ERROR", Icon: AlertCircle, color: "var(--accent-crimson)" },
};

export const CallbackCard = memo(function CallbackCard({ msg }: { msg: ChatMessage }) {
  const kind = msg.kind || "callback";
  const cfg = CALLBACK_META[kind] ?? CALLBACK_META.callback;
  const Icon = cfg.Icon;
  const metaTrim = (msg.meta ?? "").trim();
  const showMeta =
    metaTrim.length > 0 &&
    metaTrim.toLowerCase() !== cfg.badge.toLowerCase() &&
    metaTrim.toLowerCase() !== kind.toLowerCase();

  return (
    <div className={`cb-card cb-${kind}`} data-testid={`callback-card-${kind}`}>
      <div className="cb-card-inline">
        <span className="cb-card-prefix">
          <Icon size={12.5} color={cfg.color} style={{ flexShrink: 0 }} />
          <span
            className="pill"
            style={{
              fontSize: 9.5,
              fontWeight: 700,
              padding: "1px 6px",
              color: cfg.color,
              borderColor: cfg.color,
              lineHeight: 1.35,
            }}
          >
            {cfg.badge}
          </span>
          {showMeta && (
            <strong className="mono" style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
              {metaTrim}
            </strong>
          )}
        </span>
        <span className="cb-card-text">{msg.text}</span>
        {msg.time && <span className="cb-card-time">{msg.time}</span>}
      </div>
    </div>
  );
});

export const ThinkingBlock = memo(function ThinkingBlock({
  thinking,
  live = false,
}: {
  thinking: string;
  live?: boolean;
}) {
  const [open, setOpen] = useState(live);
  const chars = thinking.length;

  return (
    <div className="thinking-block" data-testid="thinking-block">
      <button
        type="button"
        className="thinking-toggle"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
      >
        <Brain size={13} color="var(--accent-violet)" className={live ? "spin" : undefined} />
        <strong>{live ? "Thinking…" : "Thought process"}</strong>
        <span style={{ color: "var(--text-muted)", fontSize: 11 }}>({chars} chars)</span>
        <span style={{ marginLeft: "auto", display: "inline-flex" }}>
          {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
        </span>
      </button>
      {open && <div className="thinking-body">{thinking}</div>}
    </div>
  );
});

export function MessageActionBar({
  text,
  selected,
  onToggleSelect,
  onExportMd,
}: {
  text: string;
  selected: boolean;
  onToggleSelect: () => void;
  onExportMd: () => void;
}) {
  const [copied, setCopied] = useState(false);

  const handleCopy = async () => {
    try {
      await navigator.clipboard?.writeText(text);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      setCopied(false);
    }
  };

  return (
    <div className="msg-actions">
      <button type="button" className="msg-action-btn" onClick={handleCopy} aria-label="Copy message">
        {copied ? <Check size={12} color="var(--accent-emerald)" /> : <Copy size={12} />}
        <span>{copied ? "Copied" : "Copy"}</span>
      </button>
      <button type="button" className="msg-action-btn" onClick={onExportMd} aria-label="Export message to Markdown">
        <FileDown size={12} />
        <span>.md</span>
      </button>
      <button
        type="button"
        className="msg-action-btn"
        onClick={onToggleSelect}
        aria-label={selected ? "Deselect message" : "Select message"}
        style={selected ? { color: "var(--accent-emerald)" } : undefined}
      >
        {selected ? <CheckSquare size={12} /> : <Square size={12} />}
        <span>{selected ? "Selected" : "Select"}</span>
      </button>
    </div>
  );
}
