import { useEffect, useRef, useState } from "react";
import { Code2, Copy, Check, RotateCcw, Save, Scissors, Trash2, X } from "lucide-react";
import type { ChatMessage } from "../lib/ipc";

interface MessageEditorModalProps {
  message: ChatMessage;
  onSave: (msgId: string, newText: string) => void;
  onDelete: (msgId: string) => void;
  onClose: () => void;
}

export function MessageEditorModal({
  message,
  onSave,
  onDelete,
  onClose,
}: MessageEditorModalProps) {
  const initialText = message.role === "tool" ? message.output ?? message.text : message.text;
  const [draft, setDraft] = useState<string>(initialText);
  const [copied, setCopied] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
        e.preventDefault();
        onSave(message.id, draft);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [draft, message.id, onClose, onSave]);

  const roleLabel =
    message.role === "user"
      ? "User Message"
      : message.role === "assistant"
        ? "Assistant Message"
        : message.role === "tool"
          ? `Tool Output · ${message.meta || message.text || "tool"}`
          : message.role === "callback"
            ? `Callback · ${message.meta || "event"}`
            : "System Message";

  const handleTrim = () => {
    setDraft((prev) => prev.trim().replace(/\n{3,}/g, "\n\n"));
  };

  const handleWrapCodeBlock = () => {
    const el = textareaRef.current;
    if (el && el.selectionStart !== el.selectionEnd) {
      const start = el.selectionStart;
      const end = el.selectionEnd;
      const selected = draft.slice(start, end);
      const wrapped = `\n\`\`\`\n${selected}\n\`\`\`\n`;
      setDraft(draft.slice(0, start) + wrapped + draft.slice(end));
      return;
    }
    setDraft((prev) => `\`\`\`\n${prev.trim()}\n\`\`\``);
  };

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(draft);
      setCopied(true);
      setTimeout(() => {
        if (typeof window === "undefined") return;
        setCopied(false);
      }, 1400);
    } catch {
      // ignore clipboard restrictions in headless tests
    }
  };

  const linesCount = draft ? draft.split("\n").length : 0;

  return (
    <div
      className="palette-backdrop"
      role="dialog"
      aria-label="Edit message"
      data-testid="message-editor-modal"
      onClick={onClose}
    >
      <div
        className="palette-panel"
        style={{ width: 680, maxWidth: "94vw", padding: 20, gap: 14 }}
        onClick={(e) => e.stopPropagation()}
      >
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <strong style={{ fontSize: 15 }}>{roleLabel}</strong>
            {message.time && (
              <span className="pill" style={{ fontSize: 11 }}>
                {message.time}
              </span>
            )}
          </div>
          <button type="button" aria-label="Close message editor" onClick={onClose} style={{ padding: "4px 7px" }}>
            <X size={14} />
          </button>
        </div>

        {message.role === "tool" && message.input && (
          <div
            style={{
              padding: "8px 10px",
              borderRadius: 8,
              border: "1px solid var(--border-subtle)",
              background: "var(--bg-surface)",
              fontSize: 11.5,
            }}
          >
            <div style={{ fontSize: 10.5, fontWeight: 700, color: "var(--text-muted)", marginBottom: 4 }}>
              TOOL INPUT
            </div>
            <pre className="mono" style={{ margin: 0, whiteSpace: "pre-wrap", maxHeight: 96, overflow: "auto" }}>
              {message.input}
            </pre>
          </div>
        )}

        {/* Text editing toolbar */}
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            flexWrap: "wrap",
            gap: 6,
            padding: "6px 8px",
            borderRadius: 8,
            border: "1px solid var(--border-subtle)",
            background: "var(--bg-surface)",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
            <button type="button" onClick={handleTrim} style={{ padding: "4px 8px", fontSize: 11.5 }} title="Trim whitespace & collapse blank lines">
              <Scissors size={12} /> Trim
            </button>
            <button type="button" onClick={handleWrapCodeBlock} style={{ padding: "4px 8px", fontSize: 11.5 }} title="Wrap selection or text in Markdown code fence">
              <Code2 size={12} /> Code Block
            </button>
            <button type="button" onClick={() => void handleCopy()} style={{ padding: "4px 8px", fontSize: 11.5 }} title="Copy text">
              {copied ? <Check size={12} /> : <Copy size={12} />} {copied ? "Copied" : "Copy"}
            </button>
            <button type="button" onClick={() => setDraft(initialText)} style={{ padding: "4px 8px", fontSize: 11.5 }} title="Reset to original text">
              <RotateCcw size={12} /> Reset
            </button>
            <button type="button" onClick={() => setDraft("")} style={{ padding: "4px 8px", fontSize: 11.5 }} title="Clear text">
              Clear
            </button>
          </div>
          <span className="mono" style={{ fontSize: 11, color: "var(--text-muted)" }}>
            {linesCount} ln · {draft.length} ch
          </span>
        </div>

        <textarea
          ref={textareaRef}
          aria-label="Message content editor"
          data-testid="message-editor-textarea"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          rows={10}
          style={{
            width: "100%",
            minHeight: 200,
            maxHeight: "48vh",
            resize: "vertical",
            padding: 12,
            borderRadius: 10,
            border: "1px solid var(--border-strong)",
            background: "var(--bg-app)",
            color: "var(--text-primary)",
            fontFamily: "var(--font-mono)",
            fontSize: 12.5,
            lineHeight: 1.55,
          }}
        />

        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
          <button
            type="button"
            className="danger"
            data-testid="message-editor-delete"
            onClick={() => onDelete(message.id)}
          >
            <Trash2 size={13} /> Delete Message
          </button>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <button type="button" onClick={onClose}>
              Cancel
            </button>
            <button
              type="button"
              className="primary"
              data-testid="message-editor-save"
              onClick={() => onSave(message.id, draft)}
            >
              <Save size={13} /> Save Changes
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
