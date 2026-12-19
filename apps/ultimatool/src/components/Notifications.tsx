import { X } from "lucide-react";
import type { ToastItem } from "../lib/ipc";

interface Props {
  toasts: ToastItem[];
  onDismiss: (id: string) => void;
}

export function Notifications({ toasts, onDismiss }: Props) {
  if (toasts.length === 0) return null;
  return (
    <div
      style={{
        position: "fixed",
        right: 16,
        bottom: 16,
        display: "flex",
        flexDirection: "column",
        gap: 8,
        zIndex: 60,
        maxWidth: 340,
      }}
    >
      {toasts.map((t) => (
        <div
          key={t.id}
          data-testid={`toast-${t.kind}`}
          className="card"
          style={{
            padding: "10px 12px",
            display: "flex",
            justifyContent: "space-between",
            alignItems: "flex-start",
            gap: 10,
            boxShadow: "var(--shadow-modal)",
          }}
        >
          <div>
            <div style={{ fontWeight: 700, fontSize: 12 }}>{t.title}</div>
            <div style={{ fontSize: 12.5, color: "var(--text-secondary)", marginTop: 2 }}>{t.text}</div>
          </div>
          <button aria-label="Dismiss notification" onClick={() => onDismiss(t.id)} style={{ border: "none", padding: 2 }}>
            <X size={13} />
          </button>
        </div>
      ))}
    </div>
  );
}
