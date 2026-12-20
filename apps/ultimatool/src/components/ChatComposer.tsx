import {
  memo,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ClipboardEvent,
  type FormEvent,
  type KeyboardEvent,
} from "react";
import {
  Check,
  ChevronDown,
  FileText,
  Paperclip,
  Send,
  Sparkles,
  Square,
  X,
} from "lucide-react";
import {
  ADAPTER_MODELS,
  isTauriRuntime,
  providerToAdapterKind,
  type AdapterKind,
  type AttachmentItem,
  type AuthorizedAdapter,
  type ChatSession,
  type OpenedProject,
} from "../lib/ipc";

const FALLBACK_ADAPTERS: AdapterKind[] = ["Antigravity", "Claude Code", "Codex", "OpenCode", "Ollama"];
const DRAFTS_STORAGE_KEY = "ultimatool-chat-drafts";

function loadSavedDrafts(): Record<string, string> {
  try {
    const raw = localStorage.getItem(DRAFTS_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return {};
    const out: Record<string, string> = {};
    for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
      if (typeof v === "string" && v.length > 0) out[k] = v;
    }
    return out;
  } catch {
    return {};
  }
}

interface Props {
  activeChat: ChatSession | undefined;
  activeProject: OpenedProject | null;
  authorizedAdapters: AuthorizedAdapter[];
  pendingAttachments: AttachmentItem[];
  isDragging: boolean;
  onAttachClick: () => void;
  onIngestFiles: (files: FileList | File[]) => void;
  onRemoveAttachment: (idx: number) => void;
  onOpenLightbox: (src: string) => void;
  onSubmitMessage: (text: string) => void;
  onStopChat: (chatId: string) => void;
  onAdapterChange: (chatId: string, adapter: AdapterKind, provider?: string, model?: string) => void;
}

/**
 * Isolated composer owning its own per-chat `draft` state so typing NEVER re-renders
 * the Workspace message list, Markdown blocks, or sidebar (zero input lag at 60fps).
 */
export const ChatComposer = memo(function ChatComposer({
  activeChat,
  activeProject,
  authorizedAdapters,
  pendingAttachments,
  isDragging,
  onAttachClick,
  onIngestFiles,
  onRemoveAttachment,
  onOpenLightbox,
  onSubmitMessage,
  onStopChat,
  onAdapterChange,
}: Props) {
  const [draftsByChat, setDraftsByChat] = useState<Record<string, string>>(loadSavedDrafts);
  const [modelMenuOpen, setModelMenuOpen] = useState(false);

  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const modelPickerRef = useRef<HTMLDivElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const saveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const latestDraftsRef = useRef<Record<string, string>>(draftsByChat);
  latestDraftsRef.current = draftsByChat;

  const draftKey = activeChat?.id ?? "__default__";
  const draft = draftsByChat[draftKey] ?? "";

  const persistDraftsNow = (map: Record<string, string>) => {
    try {
      localStorage.setItem(DRAFTS_STORAGE_KEY, JSON.stringify(map));
    } catch {
      // ignore storage quota errors
    }
  };

  const setDraft = (next: string, immediatePersist = false) => {
    setDraftsByChat((prev) => {
      const updated = { ...prev };
      if (next.length === 0) delete updated[draftKey];
      else updated[draftKey] = next;
      latestDraftsRef.current = updated;
      if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
      if (immediatePersist) {
        persistDraftsNow(updated);
      } else {
        saveTimerRef.current = setTimeout(() => {
          persistDraftsNow(latestDraftsRef.current);
        }, 250);
      }
      return updated;
    });
  };

  useEffect(() => {
    // Flush any pending debounced draft write when switching chats.
    if (saveTimerRef.current) {
      clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
      persistDraftsNow(latestDraftsRef.current);
    }
  }, [draftKey]);

  useEffect(() => {
    return () => {
      if (saveTimerRef.current) {
        clearTimeout(saveTimerRef.current);
        persistDraftsNow(latestDraftsRef.current);
      }
    };
  }, []);

  // Close model popover on outside click or Escape.
  useEffect(() => {
    if (!modelMenuOpen) return;
    const onMouseDown = (e: MouseEvent) => {
      if (modelPickerRef.current && !modelPickerRef.current.contains(e.target as Node)) {
        setModelMenuOpen(false);
      }
    };
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape") setModelMenuOpen(false);
    };
    document.addEventListener("mousedown", onMouseDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onMouseDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [modelMenuOpen]);

  // Lightweight textarea auto-resize only when line count/height actually changes.
  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    const nextHeight = draft.includes("\n") || draft.length > 72
      ? Math.min(Math.max(28, el.scrollHeight), 180)
      : 28;
    const current = parseInt(el.style.height || "28", 10);
    if (draft.length === 0) {
      if (current !== 28) el.style.height = "28px";
      return;
    }
    if (draft.includes("\n") || draft.length > 72) {
      el.style.height = "auto";
      el.style.height = `${Math.min(el.scrollHeight, 180)}px`;
    } else if (current !== nextHeight) {
      el.style.height = `${nextHeight}px`;
    }
  }, [draft]);

  const modelOptions = useMemo(() => {
    if (authorizedAdapters.length > 0) {
      return authorizedAdapters.flatMap((a) => {
        const kind = providerToAdapterKind(a.adapter);
        const list = a.models.length > 0 ? a.models : [ADAPTER_MODELS[kind]];
        return list.map((m) => ({
          key: `${a.adapter}::${m}`,
          label: `${kind} · ${m}`,
          adapter: kind,
          provider: a.adapter,
          model: m,
        }));
      });
    }
    return FALLBACK_ADAPTERS.map((a) => ({
      key: `${a}::${ADAPTER_MODELS[a]}`,
      label: `${a} · ${ADAPTER_MODELS[a]}`,
      adapter: a,
      provider: undefined as string | undefined,
      model: ADAPTER_MODELS[a],
    }));
  }, [authorizedAdapters]);

  const currentSelectValue = useMemo(() => {
    if (!activeChat) return modelOptions[0]?.key ?? "";
    const exact = modelOptions.find(
      (o) =>
        (o.provider && activeChat.provider && o.provider === activeChat.provider && o.model === activeChat.model) ||
        (o.adapter === activeChat.adapter && o.model === activeChat.model)
    );
    if (exact) return exact.key;
    const byAdapter = modelOptions.find((o) => o.adapter === activeChat.adapter);
    return byAdapter?.key ?? modelOptions[0]?.key ?? "";
  }, [activeChat, modelOptions]);

  const submitDraft = () => {
    const trimmed = draft.trim();
    if ((!trimmed && pendingAttachments.length === 0) || !activeChat) return;
    onSubmitMessage(trimmed);
    setDraft("", true);
  };

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    submitDraft();
  };

  const handleComposerKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      submitDraft();
    }
  };

  const handlePaste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const items = e.clipboardData?.items;
    if (!items) return;
    const files: File[] = [];
    for (const item of Array.from(items)) {
      if (item.kind === "file") {
        const f = item.getAsFile();
        if (f) files.push(f);
      }
    }
    if (files.length > 0) {
      e.preventDefault();
      onIngestFiles(files);
    }
  };

  return (
    <form
      onSubmit={handleSubmit}
      className={`chat-column composer-box ${isDragging ? "drag-active" : ""}`}
    >
      <input
        ref={fileInputRef}
        type="file"
        multiple
        style={{ display: "none" }}
        onChange={(e) => {
          if (e.target.files) {
            onIngestFiles(e.target.files);
            e.target.value = "";
          }
        }}
      />

      {pendingAttachments.length > 0 && (
        <div className="attachment-strip" data-testid="pending-attachments">
          {pendingAttachments.map((att, idx) => (
            <div key={`${att.path}-${idx}`} className="attachment-chip">
              {att.is_image && att.previewUrl ? (
                <img
                  src={att.previewUrl}
                  alt={att.name}
                  className="attachment-thumb"
                  onClick={() => onOpenLightbox(att.previewUrl!)}
                />
              ) : (
                <FileText size={14} color="var(--accent-cyan)" style={{ flexShrink: 0 }} />
              )}
              <div style={{ minWidth: 0, overflow: "hidden" }}>
                <div style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", fontWeight: 500 }}>
                  {att.name}
                </div>
                {att.size_bytes != null && att.size_bytes > 0 && (
                  <div style={{ fontSize: 10, color: "var(--text-muted)" }}>
                    {(att.size_bytes / 1024).toFixed(1)} KB
                  </div>
                )}
              </div>
              <button
                type="button"
                aria-label={`Remove attachment ${att.name}`}
                onClick={() => onRemoveAttachment(idx)}
                style={{ border: "none", background: "transparent", padding: 2, color: "var(--text-muted)" }}
              >
                <X size={12} />
              </button>
            </div>
          ))}
        </div>
      )}

      <textarea
        ref={textareaRef}
        aria-label="Message composer"
        rows={1}
        className="composer-textarea"
        placeholder={
          activeProject
            ? `Message ${activeChat?.nick || activeChat?.adapter || "assistant"} in ${activeProject.name}… (Ctrl+V to paste image, drag files here)`
            : `Message ${activeChat?.adapter ?? "assistant"}…`
        }
        value={draft}
        onPaste={handlePaste}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={handleComposerKeyDown}
      />
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
          <button
            type="button"
            aria-label="Attach files or images"
            title="Attach images or files (or Ctrl+V / drag & drop)"
            onClick={() => {
              if (isTauriRuntime()) onAttachClick();
              else fileInputRef.current?.click();
            }}
            style={{ padding: "4px 8px", border: "1px solid transparent", background: "transparent", color: "var(--text-secondary)" }}
          >
            <Paperclip size={14} />
          </button>
          <div className="model-picker" ref={modelPickerRef}>
            <button
              type="button"
              aria-label="Select model"
              aria-haspopup="listbox"
              aria-expanded={modelMenuOpen}
              className="model-picker-trigger"
              onClick={() => setModelMenuOpen((v) => !v)}
            >
              <Sparkles size={12} color="var(--accent-amber)" style={{ flexShrink: 0 }} />
              <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                {activeChat?.adapter} · {activeChat?.model}
              </span>
              <ChevronDown size={12} style={{ flexShrink: 0, opacity: 0.7 }} />
            </button>
            {modelMenuOpen && (
              <div className="model-picker-menu" role="listbox" aria-label="Models">
                {Array.from(
                  modelOptions.reduce((map, opt) => {
                    const list = map.get(opt.adapter) ?? [];
                    list.push(opt);
                    map.set(opt.adapter, list);
                    return map;
                  }, new Map<AdapterKind, typeof modelOptions>())
                ).map(([adapterGroup, opts]) => (
                  <div key={adapterGroup}>
                    <div className="model-picker-group">{adapterGroup}</div>
                    {opts.map((opt) => {
                      const selected = opt.key === currentSelectValue;
                      return (
                        <button
                          key={opt.key}
                          type="button"
                          role="option"
                          aria-selected={selected}
                          className={`model-picker-option ${selected ? "selected" : ""}`}
                          onClick={() => {
                            if (activeChat) {
                              onAdapterChange(activeChat.id, opt.adapter, opt.provider, opt.model);
                            }
                            setModelMenuOpen(false);
                          }}
                        >
                          <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                            {opt.model}
                          </span>
                          {selected && <Check size={12} color="var(--accent-amber)" style={{ flexShrink: 0 }} />}
                        </button>
                      );
                    })}
                  </div>
                ))}
              </div>
            )}
          </div>
          {activeChat?.lastUsage && (activeChat.lastUsage.input || activeChat.lastUsage.output) ? (
            <span className="mono" style={{ fontSize: 10.5, color: "var(--text-muted)" }}>
              {((activeChat.lastUsage.input ?? 0) + (activeChat.lastUsage.output ?? 0)).toLocaleString()} tok
            </span>
          ) : null}
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
          {activeChat?.running && activeChat.syncMode === "owned" && (
            <button
              type="button"
              className="danger"
              onClick={() => onStopChat(activeChat.id)}
              style={{ padding: "6px 12px" }}
            >
              <Square size={12} /> Stop
            </button>
          )}
          <button
            type="submit"
            className="primary"
            style={{ padding: "6px 14px" }}
            disabled={!draft.trim() && pendingAttachments.length === 0}
          >
            <Send size={13} /> Send
          </button>
        </div>
      </div>
    </form>
  );
});
