import { useCallback, useEffect, useState } from "react";
import {
  Check,
  CheckCircle2,
  Copy,
  FolderOpen,
  Pencil,
  Plus,
  Search,
  Shield,
  Trash2,
  X,
} from "lucide-react";
import {
  addJournalTodo,
  browseJournal,
  deleteJournalEntry,
  editJournalEntry,
  getJournalEntry,
  type BridgeContext,
  type JournalEntryDetail,
  type JournalItem,
  type MessageHookItem,
  type OpenedProject,
  type VerifierGateStatus,
} from "../lib/ipc";

type InspectorTab = "todos" | "hooks" | "info";
type TodoFilter = "open" | "closed" | "all";

interface Props {
  dataDir: string;
  activeProject: OpenedProject | null;
  hooks: MessageHookItem[];
  fallbackJournal: JournalItem[];
  verifierGate?: VerifierGateStatus;
  onClose: () => void;
}

export function ProjectInspector({
  dataDir,
  activeProject,
  hooks,
  fallbackJournal,
  verifierGate,
  onClose,
}: Props) {
  const [tab, setTab] = useState<InspectorTab>("todos");
  const [filter, setFilter] = useState<TodoFilter>("open");
  const [query, setQuery] = useState("");
  const [entries, setEntries] = useState<JournalEntryDetail[]>([]);
  const [total, setTotal] = useState<number>(0);
  const [loading, setLoading] = useState<boolean>(false);
  const [copiedPath, setCopiedPath] = useState<boolean>(false);

  const [expandedId, setExpandedId] = useState<number | null>(null);
  const [editingId, setEditingId] = useState<number | null>(null);
  const [editBody, setEditBody] = useState("");
  const [editTags, setEditTags] = useState("");
  const [saving, setSaving] = useState(false);

  const [creating, setCreating] = useState(false);
  const [newBody, setNewBody] = useState("");
  const [newTags, setNewTags] = useState("");

  const ctx: BridgeContext | null =
    activeProject && dataDir ? { data_dir: dataDir, root: activeProject.root } : null;

  const loadTodos = useCallback(async () => {
    if (!ctx) {
      setEntries([]);
      setTotal(0);
      return;
    }
    setLoading(true);
    const openParam = filter === "open" ? true : filter === "closed" ? false : undefined;
    const res = await browseJournal(ctx, {
      query: query.trim() || undefined,
      flag: "todo",
      open: openParam,
      limit: 60,
    });
    setLoading(false);
    if (res.connected) {
      setEntries(res.entries);
      setTotal(res.total);
    } else {
      // Offline/preview fallback from dashboard snapshot
      const mapped: JournalEntryDetail[] = fallbackJournal
        .filter((j) => (filter === "open" ? j.status !== "verified" : true))
        .map((j) => ({
          id: j.id,
          category: "todo",
          body: j.title,
          title: j.title,
          tags: j.tags,
          flags: ["todo"],
          open: j.status !== "verified",
        }));
      setEntries(mapped);
      setTotal(mapped.length);
    }
  }, [ctx?.data_dir, ctx?.root, filter, query, fallbackJournal]);

  useEffect(() => {
    const t = setTimeout(() => {
      void loadTodos();
    }, query ? 180 : 0);
    return () => clearTimeout(t);
  }, [loadTodos, query]);

  const handleExpand = async (item: JournalEntryDetail) => {
    if (expandedId === item.id) {
      setExpandedId(null);
      if (editingId === item.id) setEditingId(null);
      return;
    }
    setExpandedId(item.id);
    if (ctx) {
      const full = await getJournalEntry(ctx, item.id);
      if (full) {
        setEntries((prev) => prev.map((e) => (e.id === item.id ? full : e)));
      }
    }
  };

  const handleStartEdit = async (item: JournalEntryDetail) => {
    setExpandedId(item.id);
    let current = item;
    if (ctx) {
      const full = await getJournalEntry(ctx, item.id);
      if (full) {
        current = full;
        setEntries((prev) => prev.map((e) => (e.id === item.id ? full : e)));
      }
    }
    setEditingId(current.id);
    setEditBody(current.body);
    setEditTags(current.tags.join(", "));
  };

  const handleSaveEdit = async (id: number) => {
    if (!ctx || !editBody.trim()) return;
    setSaving(true);
    const parsedTags = editTags
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const updated = await editJournalEntry(ctx, id, editBody.trim(), parsedTags);
    setSaving(false);
    if (updated) {
      setEntries((prev) => prev.map((e) => (e.id === id ? updated : e)));
      setEditingId(null);
    }
  };

  const handleDelete = async (id: number) => {
    if (!ctx) return;
    const ok = await deleteJournalEntry(ctx, id);
    if (ok) {
      setEntries((prev) => prev.filter((e) => e.id !== id));
      setTotal((n) => Math.max(0, n - 1));
      if (expandedId === id) setExpandedId(null);
      if (editingId === id) setEditingId(null);
    }
  };

  const handleCreateTodo = async () => {
    if (!ctx || !newBody.trim()) return;
    setSaving(true);
    const parsedTags = newTags
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const created = await addJournalTodo(ctx, newBody.trim(), parsedTags);
    setSaving(false);
    if (created) {
      setCreating(false);
      setNewBody("");
      setNewTags("");
      void loadTodos();
    }
  };

  const handleCopyPath = () => {
    if (!activeProject) return;
    void navigator.clipboard?.writeText(activeProject.root);
    setCopiedPath(true);
    setTimeout(() => setCopiedPath(false), 1500);
  };

  return (
    <aside className="inspector-drawer" data-testid="project-inspector">
      {/* Compact Header Strip */}
      <div className="inspector-header">
        <span className="inspector-title">Project Inspector</span>
        <button
          type="button"
          aria-label="Close project inspector"
          onClick={onClose}
          style={{ border: "none", background: "transparent", padding: 3, color: "var(--text-muted)" }}
        >
          <X size={14} />
        </button>
      </div>

      {!activeProject ? (
        <div className="card" style={{ padding: 12, fontSize: 12.5, color: "var(--text-secondary)" }}>
          No project open. Click <strong>Open Project</strong> to inspect a <code>.harness</code> workspace.
        </div>
      ) : (
        <>
          {/* Compact Single-Row Project Identity */}
          <div className="inspector-project-row">
            <FolderOpen size={14} color="var(--accent-indigo-bright)" style={{ flexShrink: 0 }} />
            <strong
              style={{
                fontSize: 13,
                overflow: "hidden",
                textOverflow: "ellipsis",
                whiteSpace: "nowrap",
                flex: 1,
                minWidth: 0,
              }}
              title={activeProject.root}
            >
              {activeProject.name}
            </strong>
            <span className={`pill ${activeProject.has_harness ? "emerald" : ""}`} style={{ fontSize: 10, padding: "1px 6px" }}>
              {activeProject.has_harness ? ".harness" : "folder"}
            </span>
            <button
              type="button"
              aria-label="Copy project path"
              title="Copy project path"
              onClick={handleCopyPath}
              style={{ border: "none", background: "transparent", padding: 3, color: "var(--text-muted)" }}
            >
              {copiedPath ? <Check size={12.5} color="var(--accent-emerald)" /> : <Copy size={12.5} />}
            </button>
          </div>

          {/* Segmented Utility Tabs: Todos | Hooks | Info */}
          <div className="inspector-tabs" role="tablist" aria-label="Inspector sections">
            <button
              type="button"
              role="tab"
              aria-selected={tab === "todos"}
              className={`inspector-tab ${tab === "todos" ? "active" : ""}`}
              onClick={() => setTab("todos")}
            >
              Todos ({total})
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "hooks"}
              className={`inspector-tab ${tab === "hooks" ? "active" : ""}`}
              onClick={() => setTab("hooks")}
            >
              Hooks ({hooks.length})
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "info"}
              className={`inspector-tab ${tab === "info" ? "active" : ""}`}
              onClick={() => setTab("info")}
            >
              Info
            </button>
          </div>

          {tab === "todos" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 8, flex: 1, minHeight: 0 }}>
              {/* Search Bar */}
              <div style={{ position: "relative" }}>
                <Search
                  size={12.5}
                  style={{
                    position: "absolute",
                    left: 9,
                    top: "50%",
                    transform: "translateY(-50%)",
                    color: "var(--text-muted)",
                    pointerEvents: "none",
                  }}
                />
                <input
                  type="text"
                  aria-label="Search project todos"
                  placeholder="Search #id, text, tag…"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  style={{ width: "100%", padding: "6px 26px 6px 28px", fontSize: 12 }}
                />
                {query && (
                  <button
                    type="button"
                    aria-label="Clear todo search"
                    onClick={() => setQuery("")}
                    style={{
                      position: "absolute",
                      right: 5,
                      top: "50%",
                      transform: "translateY(-50%)",
                      border: "none",
                      background: "transparent",
                      padding: 2,
                      color: "var(--text-muted)",
                    }}
                  >
                    <X size={12} />
                  </button>
                )}
              </div>

              {/* Filter Chips + New Todo Button */}
              <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
                {(["open", "closed", "all"] as TodoFilter[]).map((f) => (
                  <button
                    key={f}
                    type="button"
                    className={`inspector-chip ${filter === f ? "active" : ""}`}
                    onClick={() => setFilter(f)}
                  >
                    {f === "open" ? "Open" : f === "closed" ? "Closed" : "All"}
                  </button>
                ))}
                <button
                  type="button"
                  className="inspector-chip"
                  style={{ marginLeft: "auto" }}
                  aria-label="New todo"
                  onClick={() => setCreating((v) => !v)}
                >
                  <Plus size={11} /> New
                </button>
              </div>

              {/* Inline Create New Todo Form */}
              {creating && (
                <div className="inspector-card editing" data-testid="inspector-new-todo">
                  <textarea
                    aria-label="New todo description"
                    placeholder="Describe the todo…"
                    value={newBody}
                    onChange={(e) => setNewBody(e.target.value)}
                    rows={3}
                    className="inspector-textarea"
                  />
                  <input
                    type="text"
                    aria-label="New todo tags"
                    placeholder="tags (comma-separated, e.g. ux, bug)"
                    value={newTags}
                    onChange={(e) => setNewTags(e.target.value)}
                    style={{ width: "100%", padding: "4px 8px", fontSize: 11.5 }}
                  />
                  <div style={{ display: "flex", gap: 6 }}>
                    <button
                      type="button"
                      className="primary"
                      disabled={saving || !newBody.trim()}
                      onClick={() => void handleCreateTodo()}
                      style={{ padding: "4px 10px", fontSize: 11.5 }}
                    >
                      Create
                    </button>
                    <button
                      type="button"
                      onClick={() => setCreating(false)}
                      style={{ padding: "4px 10px", fontSize: 11.5 }}
                    >
                      Cancel
                    </button>
                  </div>
                </div>
              )}

              {/* Scrollable Todos List */}
              <div style={{ flex: 1, minHeight: 0, overflowY: "auto", display: "flex", flexDirection: "column", gap: 7 }}>
                {loading && entries.length === 0 ? (
                  <div style={{ fontSize: 12, color: "var(--text-muted)", padding: "12px 4px" }}>
                    Loading todos…
                  </div>
                ) : entries.length === 0 ? (
                  <div style={{ fontSize: 12, color: "var(--text-muted)", padding: "12px 4px" }}>
                    No matching todos found.
                  </div>
                ) : (
                  entries.map((item) => {
                    const isExpanded = expandedId === item.id;
                    const isEditing = editingId === item.id;
                    return (
                      <div
                        key={item.id}
                        data-testid={`inspector-todo-${item.id}`}
                        className={`inspector-card ${isEditing ? "editing" : ""}`}
                      >
                        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                          <button
                            type="button"
                            onClick={() => void handleExpand(item)}
                            style={{
                              flex: 1,
                              border: "none",
                              background: "transparent",
                              padding: 0,
                              justifyContent: "flex-start",
                              minWidth: 0,
                              gap: 6,
                              textAlign: "left",
                            }}
                          >
                            <span className="mono" style={{ fontSize: 11, color: "var(--text-muted)" }}>
                              #{item.id}
                            </span>
                            <span
                              className={`pill ${item.open ? "indigo" : "emerald"}`}
                              style={{ fontSize: 9.5, padding: "0 6px" }}
                            >
                              {item.open ? "todo" : "done"}
                            </span>
                          </button>
                          <button
                            type="button"
                            aria-label={`Edit todo #${item.id}`}
                            title="Edit todo"
                            onClick={() => void handleStartEdit(item)}
                            style={{ border: "none", background: "transparent", padding: 3, color: "var(--text-muted)" }}
                          >
                            <Pencil size={12} />
                          </button>
                          <button
                            type="button"
                            aria-label={`Delete todo #${item.id}`}
                            title="Delete todo"
                            onClick={() => void handleDelete(item.id)}
                            style={{ border: "none", background: "transparent", padding: 3, color: "var(--accent-crimson)" }}
                          >
                            <Trash2 size={12} />
                          </button>
                        </div>

                        {isEditing ? (
                          <div style={{ display: "flex", flexDirection: "column", gap: 6, marginTop: 6 }}>
                            <textarea
                              aria-label={`Edit body for todo #${item.id}`}
                              value={editBody}
                              onChange={(e) => setEditBody(e.target.value)}
                              rows={5}
                              className="inspector-textarea"
                            />
                            <input
                              type="text"
                              aria-label={`Edit tags for todo #${item.id}`}
                              value={editTags}
                              onChange={(e) => setEditTags(e.target.value)}
                              placeholder="tags (comma-separated)"
                              style={{ width: "100%", padding: "4px 8px", fontSize: 11.5 }}
                            />
                            <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                              <button
                                type="button"
                                className="primary"
                                disabled={saving || !editBody.trim()}
                                onClick={() => void handleSaveEdit(item.id)}
                                style={{ padding: "4px 10px", fontSize: 11.5 }}
                              >
                                Save
                              </button>
                              <button
                                type="button"
                                onClick={() => setEditingId(null)}
                                style={{ padding: "4px 10px", fontSize: 11.5 }}
                              >
                                Cancel
                              </button>
                            </div>
                          </div>
                        ) : (
                          <>
                            <div
                              role="button"
                              tabIndex={0}
                              onClick={() => void handleExpand(item)}
                              onKeyDown={(e) => {
                                if (e.key === "Enter" || e.key === " ") void handleExpand(item);
                              }}
                              style={{
                                marginTop: 4,
                                fontSize: 12,
                                lineHeight: 1.45,
                                color: "var(--text-primary)",
                                whiteSpace: isExpanded ? "pre-wrap" : "normal",
                                cursor: "pointer",
                                wordBreak: "break-word",
                              }}
                            >
                              {isExpanded ? item.body : item.title}
                            </div>
                            {item.tags.length > 0 && (
                              <div style={{ display: "flex", flexWrap: "wrap", gap: 4, marginTop: 6 }}>
                                {item.tags.slice(0, isExpanded ? 12 : 4).map((t) => (
                                  <span key={t} className="inspector-tag">
                                    {t}
                                  </span>
                                ))}
                              </div>
                            )}
                          </>
                        )}
                      </div>
                    );
                  })
                )}
              </div>
            </div>
          )}

          {tab === "hooks" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 8, overflowY: "auto" }}>
              {hooks.length === 0 ? (
                <div className="card" style={{ padding: 12, fontSize: 12, color: "var(--text-muted)" }}>
                  No message hooks configured for this project.
                </div>
              ) : (
                hooks.map((h) => (
                  <div key={`${h.scope}-${h.name}`} className="inspector-card">
                    <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 6 }}>
                      <strong className="mono" style={{ fontSize: 12 }}>{h.name}</strong>
                      <span className="pill" style={{ fontSize: 10, padding: "1px 6px" }}>{h.scope}</span>
                    </div>
                  </div>
                ))
              )}
            </div>
          )}

          {tab === "info" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <div className="inspector-card">
                <div style={{ fontSize: 11, fontWeight: 700, color: "var(--text-muted)", textTransform: "uppercase", marginBottom: 4 }}>
                  Workspace Path
                </div>
                <div className="mono" style={{ fontSize: 11.5, color: "var(--text-secondary)", wordBreak: "break-all" }}>
                  {activeProject.root}
                </div>
              </div>

              {verifierGate && verifierGate.active && (
                <div className="inspector-card" data-testid="verifier-gate-card" style={{ borderColor: "var(--accent-amber-border)" }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 700, fontSize: 12.5 }}>
                    <Shield size={13} color="var(--accent-amber)" />
                    VERIFY GATE · R{Math.max(1, verifierGate.round)}
                  </div>
                  <div style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 4 }}>
                    Phase: {verifierGate.phase}
                  </div>
                </div>
              )}

              <div className="inspector-card" style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <CheckCircle2 size={13} color={activeProject.has_harness ? "var(--accent-emerald)" : "var(--text-muted)"} />
                  <span>{activeProject.has_harness ? ".harness contract active" : "No .harness directory"}</span>
                </div>
                <div style={{ color: "var(--text-muted)", fontSize: 11.5 }}>
                  Hooks: {hooks.length} · Todos: {total}
                </div>
              </div>
            </div>
          )}
        </>
      )}
    </aside>
  );
}
