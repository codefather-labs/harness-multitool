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
  Mic,
  MicOff,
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

export interface SlashCommandDef {
  cmd: string;
  usage: string;
  description: string;
}

export const SLASH_COMMANDS: SlashCommandDef[] = [
  { cmd: "/research", usage: "/research [off]", description: "Toggle Research Pipeline mode (strict read-only investigation)" },
  { cmd: "/plan", usage: "/plan [off]", description: "Toggle Planning Pipeline mode" },
  { cmd: "/stepdebug", usage: "/stepdebug [off]", description: "Toggle step-debug mode" },
  { cmd: "/protocol", usage: "/protocol <name|file|link|off>", description: "Propose or stop a behavioral protocol" },
  { cmd: "/protocols", usage: "/protocols", description: "List available project & user protocols" },
  { cmd: "/skills", usage: "/skills", description: "List harness skills (.harness/skills)" },
  { cmd: "/monitors", usage: "/monitors [stop <id>]", description: "List or stop active daemon monitors" },
  { cmd: "/nick", usage: "/nick <name>", description: "Set this session's agent display name" },
  { cmd: "/task", usage: "/task <command>", description: "Send a task with verification check" },
  { cmd: "/init", usage: "/init", description: "Scaffold .harness/ and docs/ directories" },
  { cmd: "/clear", usage: "/clear", description: "Clear visible chat transcript" },
  { cmd: "/dashboard", usage: "/dashboard", description: "Open Project Dashboard (Updates)" },
  { cmd: "/settings", usage: "/settings", description: "Open Settings Control Center" },
  { cmd: "/zen", usage: "/zen [off]", description: "Toggle fullscreen Zen Mode (latest message only)" },
  { cmd: "/orchestrate", usage: "/orchestrate [off]", description: "Toggle Orchestra master mode" },
  { cmd: "/spawn", usage: "/spawn", description: "Spawn a slave agent in a dedicated window" },
  { cmd: "/rooms", usage: "/rooms", description: "Open Orchestra Rooms (R) group chat" },
  { cmd: "/exit", usage: "/exit", description: "Leave or close current session" },
];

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
  onUnqueueLast?: () => string | null;
  onTranscribeVoice?: (audioBase64: string, mimeType: string) => Promise<string | null>;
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
  onUnqueueLast,
  onTranscribeVoice,
}: Props) {
  const [draftsByChat, setDraftsByChat] = useState<Record<string, string>>(loadSavedDrafts);
  const [modelMenuOpen, setModelMenuOpen] = useState(false);
  const [slashIndex, setSlashIndex] = useState(0);
  const [isRecording, setIsRecording] = useState(false);
  const mediaRecorderRef = useRef<MediaRecorder | null>(null);
  const audioChunksRef = useRef<Blob[]>([]);
  const historyIdxRef = useRef<number | null>(null);
  const liveDraftRef = useRef<string>("");

  const userHistory = useMemo(() => {
    if (!activeChat) return [] as string[];
    const list: string[] = [];
    for (const m of activeChat.messages) {
      if (m.role === "user") {
        const text = m.text.trim();
        if (text && list[list.length - 1] !== text) {
          list.push(text);
        }
      }
    }
    return list;
  }, [activeChat?.messages]);

  useEffect(() => {
    historyIdxRef.current = null;
    liveDraftRef.current = "";
  }, [activeChat?.id]);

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
    const onInsertRef = (ev: Event) => {
      const detail = (ev as CustomEvent<{ text?: string }>).detail;
      const token = detail?.text?.trim();
      if (!token) return;
      setDraftsByChat((prev) => {
        const cur = prev[draftKey] ?? "";
        const sep = cur.length > 0 && !/\s$/.test(cur) ? " " : "";
        const next = `${cur}${sep}${token} `;
        const updated = { ...prev, [draftKey]: next };
        latestDraftsRef.current = updated;
        persistDraftsNow(updated);
        return updated;
      });
      setTimeout(() => textareaRef.current?.focus(), 0);
    };
    window.addEventListener("ultimatool:insert-ref", onInsertRef);
    return () => window.removeEventListener("ultimatool:insert-ref", onInsertRef);
  }, [draftKey]);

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

  const slashMatches = useMemo(() => {
    if (!draft.startsWith("/") || draft.includes("\n") || draft.includes(" ")) return [];
    const q = draft.toLowerCase();
    return SLASH_COMMANDS.filter((c) => c.cmd.startsWith(q));
  }, [draft]);

  useEffect(() => {
    setSlashIndex(0);
  }, [draft]);

  const applySlashSelection = (item: SlashCommandDef) => {
    const needsArg = item.usage.includes("<");
    if (needsArg) {
      setDraft(`${item.cmd} `, false);
      textareaRef.current?.focus();
    } else {
      onSubmitMessage(item.cmd);
      setDraft("", true);
    }
  };

  const submitDraft = () => {
    const trimmed = draft.trim();
    if ((!trimmed && pendingAttachments.length === 0) || !activeChat) return;
    historyIdxRef.current = null;
    liveDraftRef.current = "";
    onSubmitMessage(trimmed);
    setDraft("", true);
  };

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    submitDraft();
  };

  const handleComposerKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (slashMatches.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setSlashIndex((i) => (i + 1) % slashMatches.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setSlashIndex((i) => (i - 1 + slashMatches.length) % slashMatches.length);
        return;
      }
      if (e.key === "Tab") {
        e.preventDefault();
        const picked = slashMatches[slashIndex];
        if (picked) {
          setDraft(`${picked.cmd} `, false);
        }
        return;
      }
      if (e.key === "Enter" && !e.shiftKey) {
        const exact = slashMatches.find((c) => c.cmd === draft.trim().toLowerCase());
        if (!exact && slashMatches[slashIndex]) {
          e.preventDefault();
          applySlashSelection(slashMatches[slashIndex]);
          return;
        }
      }
    }
    if (e.key === "ArrowUp") {
      const selStart = e.currentTarget.selectionStart ?? 0;
      const onFirstLine = !draft.slice(0, selStart).includes("\n");
      if (onFirstLine) {
        if (draft.length === 0 && historyIdxRef.current === null && onUnqueueLast) {
          const pulled = onUnqueueLast();
          if (pulled) {
            e.preventDefault();
            setDraft(pulled, false);
            return;
          }
        }
        if (userHistory.length > 0) {
          e.preventDefault();
          if (historyIdxRef.current === null) {
            liveDraftRef.current = draft;
            const nextIdx = userHistory.length - 1;
            historyIdxRef.current = nextIdx;
            setDraft(userHistory[nextIdx], false);
          } else if (historyIdxRef.current > 0) {
            const nextIdx = historyIdxRef.current - 1;
            historyIdxRef.current = nextIdx;
            setDraft(userHistory[nextIdx], false);
          }
          return;
        }
      }
    }
    if (e.key === "ArrowDown" && historyIdxRef.current !== null) {
      const selEnd = e.currentTarget.selectionEnd ?? draft.length;
      const onLastLine = !draft.slice(selEnd).includes("\n");
      if (onLastLine) {
        e.preventDefault();
        if (historyIdxRef.current < userHistory.length - 1) {
          const nextIdx = historyIdxRef.current + 1;
          historyIdxRef.current = nextIdx;
          setDraft(userHistory[nextIdx], false);
        } else {
          historyIdxRef.current = null;
          setDraft(liveDraftRef.current, false);
        }
        return;
      }
    }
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

  const handleToggleVoiceRecord = async () => {
    if (isRecording) {
      setIsRecording(false);
      try {
        mediaRecorderRef.current?.stop();
      } catch {
        // ignore
      }
      return;
    }
    if (typeof navigator === "undefined" || !navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") {
      if (onTranscribeVoice) {
        const text = await onTranscribeVoice("", "audio/webm");
        if (text) setDraft(draft ? `${draft} ${text}` : text, true);
      }
      return;
    }
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      const recorder = new MediaRecorder(stream);
      audioChunksRef.current = [];
      recorder.ondataavailable = (ev) => {
        if (ev.data.size > 0) audioChunksRef.current.push(ev.data);
      };
      recorder.onstop = () => {
        stream.getTracks().forEach((t) => t.stop());
        const blob = new Blob(audioChunksRef.current, { type: recorder.mimeType || "audio/webm" });
        const reader = new FileReader();
        reader.onloadend = () => {
          const dataUrl = typeof reader.result === "string" ? reader.result : "";
          const b64 = dataUrl.includes(",") ? dataUrl.split(",")[1] : "";
          if (b64 && onTranscribeVoice) {
            void onTranscribeVoice(b64, blob.type || "audio/webm").then((text) => {
              if (text) setDraft(draft ? `${draft} ${text}` : text, true);
            });
          }
        };
        reader.readAsDataURL(blob);
      };
      mediaRecorderRef.current = recorder;
      recorder.start();
      setIsRecording(true);
    } catch {
      setIsRecording(false);
    }
  };

  return (
    <form
      onSubmit={handleSubmit}
      className={`chat-column composer-box ${isDragging ? "drag-active" : ""}`}
      style={{ position: "relative" }}
    >
      {slashMatches.length > 0 && (
        <div className="slash-menu" role="listbox" aria-label="Slash commands" data-testid="slash-menu">
          {slashMatches.map((item, idx) => (
            <button
              key={item.cmd}
              type="button"
              role="option"
              aria-selected={idx === slashIndex}
              className={`slash-menu-item ${idx === slashIndex ? "selected" : ""}`}
              onMouseEnter={() => setSlashIndex(idx)}
              onMouseDown={(e) => {
                e.preventDefault();
                applySlashSelection(item);
              }}
            >
              <span className="mono" style={{ fontWeight: 650, color: "var(--accent-indigo-bright)" }}>
                {item.usage}
              </span>
              <span style={{ fontSize: 11.5, color: "var(--text-secondary)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                {item.description}
              </span>
            </button>
          ))}
        </div>
      )}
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
          <button
            type="button"
            aria-label={isRecording ? "Stop voice recording" : "Record voice message"}
            data-testid="voice-mic-btn"
            title={isRecording ? "Stop recording and transcribe" : "Record voice note (STT)"}
            onClick={() => void handleToggleVoiceRecord()}
            style={{
              padding: "4px 8px",
              border: "1px solid transparent",
              background: isRecording ? "var(--accent-crimson-soft)" : "transparent",
              color: isRecording ? "var(--accent-crimson)" : "var(--text-secondary)",
            }}
          >
            {isRecording ? <MicOff size={14} /> : <Mic size={14} />}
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
