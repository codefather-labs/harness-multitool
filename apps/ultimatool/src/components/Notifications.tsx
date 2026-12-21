import { X } from "lucide-react";
import type { ToastItem } from "../lib/ipc";

interface Props {
  toasts: ToastItem[];
  zenMode?: boolean;
  onDismiss: (id: string) => void;
}

export function Notifications({ toasts, zenMode = false, onDismiss }: Props) {
  if (toasts.length === 0) return null;
  return (
    <div
      className={zenMode ? "zen-toast-stack" : undefined}
      style={
        zenMode
          ? {
              position: "fixed",
              left: "50%",
              transform: "translateX(-50%)",
              top: 22,
              display: "flex",
              flexDirection: "column",
              alignItems: "center",
              gap: 8,
              zIndex: 85,
              maxWidth: 460,
              width: "calc(100% - 48px)",
              pointerEvents: "none",
            }
          : {
              position: "fixed",
              right: 16,
              top: 52,
              display: "flex",
              flexDirection: "column",
              gap: 8,
              zIndex: 60,
              maxWidth: 340,
            }
      }
    >
      {toasts.map((t) => (
        <div
          key={t.id}
          data-testid={`toast-${t.kind}`}
          className={zenMode ? "card zen-toast-item" : "card"}
          style={{
            padding: zenMode ? "8px 14px" : "10px 12px",
            display: "flex",
            justifyContent: zenMode ? "center" : "space-between",
            alignItems: zenMode ? "center" : "flex-start",
            textAlign: zenMode ? "center" : "left",
            gap: 10,
            boxShadow: "var(--shadow-modal)",
            pointerEvents: "auto",
          }}
        >
          <div>
            <div style={{ fontWeight: 600, fontSize: 12 }}>{t.title}</div>
            <div style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 2 }}>{t.text}</div>
          </div>
          <button aria-label="Dismiss notification" onClick={() => onDismiss(t.id)} style={{ border: "none", padding: 2 }}>
            <X size={13} />
          </button>
        </div>
      ))}
    </div>
  );
}
