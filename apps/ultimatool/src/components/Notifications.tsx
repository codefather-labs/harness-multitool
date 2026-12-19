import {
  Bell,
  Bot,
  CheckCircle2,
  Gamepad2,
  Mic,
  Radio,
  Send,
  Shield,
  Webhook,
  X,
} from "lucide-react";
import type { InboundKind, ToastItem } from "../lib/ipc";

export const SAMPLE_TOASTS: ToastItem[] = [
  { id: "t-tg", kind: "telegram", title: "TELEGRAM · @owner", text: "Push to main and cut release v0.1.1" },
  { id: "t-voice", kind: "voice", title: "VOICE · 0:24", text: "Add Dark and Light themes to Harness Ultimatool" },
  { id: "t-agent", kind: "agent", title: "AGENT A2A · windows → linux", text: "skyrim-dev: Failover candidate #1 healthy" },
  { id: "t-cb", kind: "callback", title: "CALLBACK · con243-u4", meta: "HTTP 200", text: "PASS: All overlays & 16-section Settings verified" },
  { id: "t-hook", kind: "hook", title: "HOOK · captain-greeting [session]", text: "UserPromptSubmit behavioral protocol injected" },
  { id: "t-proto", kind: "protocol", title: "PROTOCOL · reverse-engineering", meta: "BOUND", text: "Protocol rules active on current turn" },
  { id: "t-rem", kind: "reminder", title: "REMINDER #12 · every 10m", text: "Check cross-platform desktop release artifacts" },
  { id: "t-game", kind: "game", title: "GAME · Texas Hold'em Table #4", text: "Your turn to act · Pot 420" },
];

function accentFor(kind: InboundKind): string {
  switch (kind) {
    case "telegram":
      return "var(--accent-blue)";
    case "voice":
      return "var(--accent-violet)";
    case "agent":
      return "var(--accent-cyan)";
    case "callback":
      return "var(--accent-emerald)";
    case "hook":
    case "protocol":
    case "reminder":
    case "game":
      return "var(--accent-amber)";
    default:
      return "var(--border-strong)";
  }
}

function IconFor({ kind }: { kind: InboundKind }) {
  const color = accentFor(kind);
  switch (kind) {
    case "telegram":
      return <Send size={13} color={color} />;
    case "voice":
      return <Mic size={13} color={color} />;
    case "agent":
      return <Bot size={13} color={color} />;
    case "callback":
      return <CheckCircle2 size={13} color={color} />;
    case "hook":
      return <Webhook size={13} color={color} />;
    case "protocol":
      return <Shield size={13} color={color} />;
    case "game":
      return <Gamepad2 size={13} color={color} />;
    default:
      return <Bell size={13} color={color} />;
  }
}

interface Props {
  toasts: ToastItem[];
  onDismiss: (id: string) => void;
  banner?: { kind: "reconnecting" | "failover" | "moving"; text: string; progress?: number } | null;
}

export function Notifications({ toasts, onDismiss, banner }: Props) {
  return (
    <>
      {banner && (
        <div
          data-testid="status-banner"
          style={{
            padding: "6px 14px",
            background: banner.kind === "failover" ? "var(--accent-emerald-soft)" : "var(--accent-amber-soft)",
            borderBottom: "1px solid var(--border-subtle)",
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            fontSize: 12,
          }}
        >
          <span style={{ display: "inline-flex", alignItems: "center", gap: 6, fontWeight: 600 }}>
            <Radio size={13} /> {banner.text}
          </span>
          {typeof banner.progress === "number" && (
            <span className="mono">{banner.progress}%</span>
          )}
        </div>
      )}

      {toasts.length > 0 && (
        <div
          aria-label="Notifications"
          style={{
            position: "fixed",
            right: 16,
            bottom: 16,
            width: 340,
            maxHeight: "70vh",
            overflowY: "auto",
            display: "flex",
            flexDirection: "column",
            gap: 8,
            zIndex: 40,
          }}
        >
          {toasts.map((t) => (
            <div
              key={t.id}
              data-testid={`toast-${t.kind}`}
              className="card"
              style={{
                padding: "9px 11px",
                borderLeft: `3px solid ${accentFor(t.kind)}`,
                boxShadow: "var(--shadow-modal)",
                display: "flex",
                flexDirection: "column",
                gap: 3,
              }}
            >
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 6 }}>
                <span style={{ fontSize: 11.5, fontWeight: 700, display: "inline-flex", alignItems: "center", gap: 5 }}>
                  <IconFor kind={t.kind} /> {t.title}
                </span>
                <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
                  {t.meta && <span className="pill">{t.meta}</span>}
                  <button
                    aria-label={`Dismiss ${t.title}`}
                    onClick={() => onDismiss(t.id)}
                    style={{ padding: "1px 4px", border: "none", background: "transparent" }}
                  >
                    <X size={12} />
                  </button>
                </div>
              </div>
              <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>{t.text}</div>
            </div>
          ))}
        </div>
      )}
    </>
  );
}
