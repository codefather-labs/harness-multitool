import { useEffect, useState, type FormEvent } from "react";
import { Bot, Check, FileText, MessageSquare, RefreshCw, RotateCcw, Send, Trash2, Users, X } from "lucide-react";
import type { AuthorizedAdapter, ChatEditCard, JournalItem, OrchestraRoom, RoomMessage } from "../lib/ipc";
import { SelectMenu } from "./SelectMenu";

const LEAVE_OPTIONS = [
  {
    id: "stop",
    label: "Stop the agent",
    description: "Every run stops now",
  },
  {
    id: "finish-command",
    label: "Let its current command finish",
    description: "The tool call under way ends, then the run stops",
  },
  {
    id: "finish-work",
    label: "Let it finish its work",
    description: "It goes on until it stops by itself, then ends",
  },
  {
    id: "keep",
    label: "Keep it running",
    description: "It stays in the daemon: Telegram and callbacks reach it",
  },
] as const;

export function LeaveModal({
  open,
  onClose,
  onConfirm,
}: {
  open: boolean;
  onClose: () => void;
  onConfirm: (mode: string, remember: boolean) => void;
}) {
  const [selected, setSelected] = useState<string>("finish-work");
  const [remember, setRemember] = useState(false);

  if (!open) return null;

  return (
    <div className="modal-backdrop" role="dialog" aria-label="Leave Session" data-testid="leave-modal" onClick={onClose}>
      <div className="modal-panel" onClick={(e) => e.stopPropagation()}>
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
          <h3 style={{ margin: 0, fontSize: 16 }}>Leave Session (CON-181)</h3>
          <button type="button" aria-label="Close leave modal" onClick={onClose} style={{ border: "none", background: "transparent", padding: 4 }}>
            <X size={15} />
          </button>
        </div>
        <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
          {LEAVE_OPTIONS.map((opt) => (
            <button
              key={opt.id}
              type="button"
              onClick={() => setSelected(opt.id)}
              style={{
                justifyContent: "space-between",
                padding: "10px 12px",
                textAlign: "left",
                borderColor: selected === opt.id ? "var(--accent-indigo)" : "var(--border-subtle)",
                background: selected === opt.id ? "var(--accent-indigo-soft)" : "var(--bg-elevated)",
              }}
            >
              <div>
                <div style={{ fontWeight: 600, fontSize: 13 }}>{opt.label}</div>
                <div style={{ fontSize: 11.5, color: "var(--text-secondary)", marginTop: 2 }}>{opt.description}</div>
              </div>
              {selected === opt.id && <Check size={14} color="var(--accent-indigo-bright)" />}
            </button>
          ))}
        </div>
        <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5, color: "var(--text-secondary)" }}>
          <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} />
          Remember my choice and do not ask again
        </label>
        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
          <button type="button" onClick={onClose}>Cancel</button>
          <button type="button" className="primary" onClick={() => onConfirm(selected, remember)}>
            Leave
          </button>
        </div>
      </div>
    </div>
  );
}

export function ChatEditModal({
  open,
  title,
  cards,
  onClose,
  onSave,
}: {
  open: boolean;
  title: string;
  cards: ChatEditCard[];
  onClose: () => void;
  onSave: (deletedIndices: number[]) => void;
}) {
  const [deleted, setDeleted] = useState<Set<number>>(() => new Set());

  if (!open) return null;

  const toggle = (idx: number) => {
    setDeleted((prev) => {
      const next = new Set(prev);
      if (next.has(idx)) next.delete(idx);
      else next.add(idx);
      return next;
    });
  };

  return (
    <div className="modal-backdrop" role="dialog" aria-label="Edit Conversation" data-testid="chat-edit-modal" onClick={onClose}>
      <div className="modal-panel" style={{ maxWidth: 640, maxHeight: "82vh" }} onClick={(e) => e.stopPropagation()}>
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
          <div>
            <h3 style={{ margin: 0, fontSize: 16 }}>Edit Conversation (CON-189)</h3>
            <div style={{ fontSize: 12, color: "var(--text-muted)", marginTop: 2 }}>{title}</div>
          </div>
          <button type="button" aria-label="Close chat editor" onClick={onClose} style={{ border: "none", background: "transparent", padding: 4 }}>
            <X size={15} />
          </button>
        </div>
        <div style={{ flex: 1, overflowY: "auto", display: "flex", flexDirection: "column", gap: 6, maxHeight: "52vh" }}>
          {cards.length === 0 ? (
            <div style={{ padding: 20, textAlign: "center", color: "var(--text-muted)", fontSize: 13 }}>
              No editable turns found in this conversation.
            </div>
          ) : (
            cards.map((c) => {
              const isDel = deleted.has(c.index);
              return (
                <div
                  key={c.index}
                  className="card"
                  style={{
                    padding: "9px 12px",
                    display: "flex",
                    justifyContent: "space-between",
                    alignItems: "center",
                    gap: 10,
                    opacity: isDel ? 0.45 : 1,
                    textDecoration: isDel ? "line-through" : "none",
                  }}
                >
                  <div style={{ minWidth: 0 }}>
                    <span className="pill mono" style={{ fontSize: 10.5, marginRight: 8 }}>{c.role}</span>
                    <span style={{ fontSize: 12.5 }}>{c.summary}</span>
                  </div>
                  <button
                    type="button"
                    aria-label={isDel ? `Restore turn ${c.index}` : `Delete turn ${c.index}`}
                    onClick={() => toggle(c.index)}
                    style={{ padding: "4px 8px", flexShrink: 0 }}
                  >
                    {isDel ? <RotateCcw size={12} /> : <Trash2 size={12} />}
                  </button>
                </div>
              );
            })
          )}
        </div>
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
          <span style={{ fontSize: 12, color: "var(--text-muted)" }}>
            {deleted.size} turn(s) marked for removal
          </span>
          <div style={{ display: "flex", gap: 8 }}>
            <button type="button" onClick={onClose}>Cancel</button>
            <button
              type="button"
              className="primary"
              disabled={deleted.size === 0}
              onClick={() => onSave(Array.from(deleted).sort((a, b) => a - b))}
            >
              Save Edited Copy
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

export function RoomsModal({
  open,
  rooms,
  activeRoomId,
  messages,
  onSelectRoom,
  onPost,
  onCloseRoom,
  onClose,
}: {
  open: boolean;
  rooms: OrchestraRoom[];
  activeRoomId: string | null;
  messages: RoomMessage[];
  onSelectRoom: (id: string) => void;
  onPost: (roomId: string, text: string) => void;
  onCloseRoom: (roomId: string, summary: string) => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState("");
  if (!open) return null;

  const activeRoom = rooms.find((r) => r.id === activeRoomId) ?? rooms[0] ?? null;

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!activeRoom || !draft.trim()) return;
    onPost(activeRoom.id, draft.trim());
    setDraft("");
  };

  return (
    <div className="modal-backdrop" role="dialog" aria-label="Orchestra Rooms" data-testid="rooms-modal" onClick={onClose}>
      <div className="modal-panel" style={{ maxWidth: 680, maxHeight: "82vh" }} onClick={(e) => e.stopPropagation()}>
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <Users size={15} color="var(--accent-indigo-bright)" />
            <h3 style={{ margin: 0, fontSize: 16 }}>Orchestra Rooms (R) (CON-203)</h3>
          </div>
          <button type="button" aria-label="Close rooms modal" onClick={onClose} style={{ border: "none", background: "transparent", padding: 4 }}>
            <X size={15} />
          </button>
        </div>

        {rooms.length === 0 ? (
          <div style={{ padding: 24, textAlign: "center", color: "var(--text-muted)", fontSize: 13 }}>
            No active Orchestra Rooms right now. Open a room via orchestration (`mode__room_open`).
          </div>
        ) : (
          <div style={{ display: "grid", gridTemplateColumns: "180px 1fr", gap: 12, minHeight: 280 }}>
            <div style={{ display: "flex", flexDirection: "column", gap: 4, borderRight: "1px solid var(--border-subtle)", paddingRight: 10 }}>
              {rooms.map((r) => (
                <button
                  key={r.id}
                  type="button"
                  onClick={() => onSelectRoom(r.id)}
                  style={{
                    justifyContent: "flex-start",
                    padding: "7px 9px",
                    background: activeRoom?.id === r.id ? "var(--bg-active)" : "transparent",
                    border: "none",
                  }}
                >
                  <MessageSquare size={12} />
                  <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    (R) {r.topic || r.id}
                  </span>
                </button>
              ))}
            </div>
            <div style={{ display: "flex", flexDirection: "column", gap: 8, minWidth: 0 }}>
              {activeRoom && (
                <>
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <strong style={{ fontSize: 13 }}>{activeRoom.topic || activeRoom.id}</strong>
                    <button
                      type="button"
                      className="danger"
                      onClick={() => onCloseRoom(activeRoom.id, "Closed from Ultimatool")}
                      style={{ padding: "3px 8px", fontSize: 11 }}
                    >
                      Close Room
                    </button>
                  </div>
                  <div style={{ flex: 1, overflowY: "auto", maxHeight: 220, display: "flex", flexDirection: "column", gap: 6 }}>
                    {messages.map((m, idx) => (
                      <div key={idx} className="card" style={{ padding: "7px 10px", fontSize: 12.5 }}>
                        <strong className="mono" style={{ fontSize: 11.5, color: "var(--accent-indigo-bright)" }}>
                          {m.from || "agent"}:
                        </strong>{" "}
                        <span>{m.text}</span>
                      </div>
                    ))}
                  </div>
                  <form onSubmit={handleSubmit} style={{ display: "flex", gap: 6 }}>
                    <input
                      aria-label="Room message"
                      placeholder="Post to room…"
                      value={draft}
                      onChange={(e) => setDraft(e.target.value)}
                      style={{ flex: 1 }}
                    />
                    <button type="submit" className="primary">
                      <Send size={12} /> Send
                    </button>
                  </form>
                </>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

export function SpawnSlaveModal({
  open,
  authorizedAdapters,
  journal,
  onSpawn,
  onClose,
}: {
  open: boolean;
  authorizedAdapters: AuthorizedAdapter[];
  journal: JournalItem[];
  onSpawn: (params: { nick: string; adapter: string; model: string; task: number }) => void;
  onClose: () => void;
}) {
  const defaultAdapter = authorizedAdapters[0]?.adapter || "agy";
  const defaultModel = authorizedAdapters[0]?.models[0] || "gemini-4-neon-medium";
  const [nick, setNick] = useState("worker-1");
  const [adapter, setAdapter] = useState(defaultAdapter);
  const [model, setModel] = useState(defaultModel);
  const [taskId, setTaskId] = useState("");

  useEffect(() => {
    if (!open) return;
    if (authorizedAdapters.length > 0 && !authorizedAdapters.some((a) => a.adapter === adapter)) {
      setAdapter(authorizedAdapters[0].adapter);
      setModel(authorizedAdapters[0].models[0] || defaultModel);
    }
  }, [open, authorizedAdapters, adapter, defaultModel]);

  if (!open) return null;

  const adapterOptions =
    authorizedAdapters.length > 0
      ? authorizedAdapters.map((a) => ({ value: a.adapter, label: a.adapter }))
      : [
          { value: "agy", label: "agy" },
          { value: "claude-code", label: "claude-code" },
          { value: "codex", label: "codex" },
          { value: "opencode", label: "opencode" },
        ];
  const currentAdapterObj = authorizedAdapters.find((a) => a.adapter === adapter);
  const modelOptions =
    currentAdapterObj && currentAdapterObj.models.length > 0
      ? currentAdapterObj.models.map((m) => ({ value: m, label: m }))
      : [{ value: model || defaultModel, label: model || defaultModel }];

  const openTodos = journal.filter((j) => j.status !== "verified").slice(0, 6);

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    const cleanNick = nick.trim();
    const parsedTask = Number(taskId.replace(/^#/, "").trim());
    if (!cleanNick || !Number.isFinite(parsedTask) || parsedTask <= 0) return;
    onSpawn({ nick: cleanNick, adapter, model, task: parsedTask });
  };

  return (
    <div className="modal-backdrop" role="dialog" aria-label="Spawn Slave Agent" data-testid="spawn-slave-modal" onClick={onClose}>
      <form
        className="modal-panel"
        style={{ maxWidth: 480 }}
        onClick={(e) => e.stopPropagation()}
        onSubmit={handleSubmit}
      >
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <Bot size={16} color="var(--accent-indigo-bright)" />
            <h3 style={{ margin: 0, fontSize: 16 }}>Spawn Slave Agent</h3>
          </div>
          <button type="button" aria-label="Close spawn slave modal" onClick={onClose} style={{ border: "none", background: "transparent", padding: 4 }}>
            <X size={15} />
          </button>
        </div>

        <label style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
          <span style={{ color: "var(--text-secondary)" }}>Slave Nick</span>
          <input
            aria-label="Slave nick"
            placeholder="worker-1"
            value={nick}
            onChange={(e) => setNick(e.target.value)}
            required
          />
        </label>

        <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 10 }}>
          <div style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
            <span style={{ color: "var(--text-secondary)" }}>Adapter</span>
            <SelectMenu
              ariaLabel="Slave adapter"
              value={adapter}
              options={adapterOptions}
              onChange={(nextAdapter) => {
                setAdapter(nextAdapter);
                const found = authorizedAdapters.find((a) => a.adapter === nextAdapter);
                if (found?.models[0]) setModel(found.models[0]);
              }}
            />
          </div>
          <div style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
            <span style={{ color: "var(--text-secondary)" }}>Model</span>
            <SelectMenu
              ariaLabel="Slave model"
              value={model}
              options={modelOptions}
              onChange={setModel}
            />
          </div>
        </div>

        <label style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
          <span style={{ color: "var(--text-secondary)" }}>Open Journal Task #ID</span>
          <input
            aria-label="Slave journal task id"
            placeholder="e.g. 2990"
            value={taskId}
            onChange={(e) => setTaskId(e.target.value)}
            required
          />
        </label>

        {openTodos.length > 0 && (
          <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
            {openTodos.map((t) => (
              <button
                key={t.id}
                type="button"
                className="pill mono"
                onClick={() => setTaskId(String(t.id))}
                style={{ fontSize: 11, cursor: "pointer" }}
                title={t.title}
              >
                #{t.id} {t.title.slice(0, 26)}
              </button>
            ))}
          </div>
        )}

        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 4 }}>
          <button type="button" onClick={onClose}>Cancel</button>
          <button type="submit" className="primary">
            <Bot size={13} /> Spawn Slave
          </button>
        </div>
      </form>
    </div>
  );
}

export function SlaveLogModal({
  open,
  nick,
  log,
  loading,
  onRefresh,
  onCloseSlave,
  onClose,
}: {
  open: boolean;
  nick: string;
  log: string;
  loading: boolean;
  onRefresh: () => void;
  onCloseSlave: () => void;
  onClose: () => void;
}) {
  if (!open) return null;

  return (
    <div className="modal-backdrop" role="dialog" aria-label={`Slave Log @${nick}`} data-testid="slave-log-modal" onClick={onClose}>
      <div className="modal-panel" style={{ maxWidth: 680, maxHeight: "82vh" }} onClick={(e) => e.stopPropagation()}>
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <FileText size={15} color="var(--accent-indigo-bright)" />
            <h3 className="mono" style={{ margin: 0, fontSize: 15 }}>Slave Log @{nick}</h3>
          </div>
          <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
            <button type="button" onClick={onRefresh} disabled={loading} style={{ padding: "4px 8px", fontSize: 11.5 }}>
              <RefreshCw size={12} /> Refresh
            </button>
            <button type="button" className="danger" onClick={onCloseSlave} style={{ padding: "4px 8px", fontSize: 11.5 }}>
              <Trash2 size={12} /> Close Slave
            </button>
            <button type="button" aria-label="Close slave log modal" onClick={onClose} style={{ border: "none", background: "transparent", padding: 4 }}>
              <X size={15} />
            </button>
          </div>
        </div>
        <pre
          className="mono"
          style={{
            margin: 0,
            padding: 12,
            borderRadius: "var(--radius-md)",
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-subtle)",
            fontSize: 11.5,
            overflow: "auto",
            maxHeight: 420,
            whiteSpace: "pre-wrap",
          }}
        >
          {loading ? "Loading slave transcript…" : log || "No log output yet."}
        </pre>
      </div>
    </div>
  );
}
