import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowUpRight,
  BookOpen,
  Bot,
  CornerDownLeft,
  FolderOpen,
  Gamepad2,
  GitBranch,
  Hash,
  MessageSquare,
  Moon,
  Network,
  Plus,
  Search,
  Settings,
  Share2,
  Sun,
  X,
} from "lucide-react";
import {
  searchProjectGraph,
  type BridgeContext,
  type ChatSession,
  type GraphSearchJournalHit,
  type GraphSearchMapHit,
  type GraphSearchNodeHit,
  type GraphSearchResult,
  type GraphSearchScope,
} from "../lib/ipc";
import type { AppView } from "../App";
import { SETTINGS_SECTIONS, type SettingsSection } from "./SettingsCenter";

export type DashboardFocusKind = "journal" | "mindmap" | "flowchart" | "graph";

type PaletteItemKind =
  | "journal"
  | "mindmap"
  | "flowchart"
  | "graph_node"
  | "chat"
  | "view"
  | "settings"
  | "action";

interface PaletteItem {
  id: string;
  kind: PaletteItemKind;
  group: string;
  badgeId?: string;
  label: string;
  snippet?: string;
  pills?: Array<{ text: string; tone?: string }>;
  hint?: string;
  refToken?: string;
  Icon: typeof Search;
  journalHit?: GraphSearchJournalHit;
  mapHit?: GraphSearchMapHit;
  nodeHit?: GraphSearchNodeHit;
  onSelect: () => void;
}

interface Props {
  open: boolean;
  chats: ChatSession[];
  resolvedTheme: "dark" | "light";
  bridgeCtx?: BridgeContext | null;
  onClose: () => void;
  onNavigate: (view: AppView) => void;
  onFocusDashboard?: (kind: DashboardFocusKind, id: number, nodeId?: number) => void;
  onInsertRef?: (refText: string) => void;
  onOpenSettingsSection: (section: SettingsSection) => void;
  onSelectChat: (chatId: string) => void;
  onNewChat: () => void;
  onOpenProject: () => void;
  onToggleTheme: () => void;
}

const SCOPES: Array<{ id: GraphSearchScope; label: string; Icon?: typeof Search }> = [
  { id: "all", label: "All" },
  { id: "graph", label: "Graph", Icon: Share2 },
  { id: "journal", label: "Journal", Icon: BookOpen },
  { id: "mindmaps", label: "Mind Maps", Icon: Network },
  { id: "flowcharts", label: "Flowcharts", Icon: GitBranch },
  { id: "chats", label: "Chats", Icon: MessageSquare },
  { id: "settings", label: "Settings", Icon: Settings },
];

function MiniMapSvg({ map }: { map: GraphSearchMapHit }) {
  const nodes = map.nodes.slice(0, 10);
  if (nodes.length === 0) {
    return (
      <div style={{ fontSize: 12, color: "var(--text-muted)" }}>
        No nodes in {map.kind} #{map.id}
      </div>
    );
  }

  if (map.kind === "flowchart") {
    const stepNodes = nodes.filter((n) => n.kind !== "topic").slice(0, 5);
    const list = stepNodes.length > 0 ? stepNodes : nodes.slice(0, 5);
    const w = 360;
    const h = 136;
    const gap = w / Math.max(list.length, 1);
    return (
      <svg viewBox={`0 0 ${w} ${h}`} width="100%" height="136" role="img" aria-label={`Flowchart #${map.id} preview`}>
        {list.map((n, idx) => {
          const cx = gap * idx + gap / 2;
          const cy = h / 2;
          const nextCx = gap * (idx + 1) + gap / 2;
          const isMatched = map.matched_node_id === n.id;
          const isDone = n.state === "done";
          const fill = isMatched
            ? "rgba(99, 102, 241, 0.24)"
            : isDone
            ? "rgba(52, 211, 153, 0.14)"
            : "var(--bg-card)";
          const stroke = isMatched ? "#6366f1" : isDone ? "#34d399" : "var(--border-strong)";
          const short = n.text.length > 14 ? `${n.text.slice(0, 13)}…` : n.text;
          return (
            <g key={n.id}>
              {idx < list.length - 1 && (
                <line
                  x1={cx + 30}
                  y1={cy}
                  x2={nextCx - 30}
                  y2={cy}
                  stroke="var(--border-strong)"
                  strokeWidth={1.5}
                />
              )}
              <rect
                x={cx - 32}
                y={cy - 18}
                width={64}
                height={36}
                rx={n.kind === "start" || n.kind === "end" ? 18 : 7}
                fill={fill}
                stroke={stroke}
                strokeWidth={isMatched ? 2 : 1.25}
              />
              <text
                x={cx}
                y={cy + 3}
                textAnchor="middle"
                fontSize={9}
                fill="var(--text-primary)"
                fontFamily="var(--font-sans)"
              >
                {short}
              </text>
            </g>
          );
        })}
      </svg>
    );
  }

  // Radial Mind Map preview
  const rootNode = nodes.find((n) => n.id === map.root) ?? nodes[0];
  const children = nodes.filter((n) => n.id !== rootNode.id).slice(0, 7);
  const cx = 180;
  const cy = 74;
  const rx = 122;
  const ry = 48;
  const rootLabel = rootNode.text.length > 18 ? `${rootNode.text.slice(0, 17)}…` : rootNode.text;

  return (
    <svg viewBox="0 0 360 148" width="100%" height="148" role="img" aria-label={`Mind map #${map.id} preview`}>
      {children.map((child, idx) => {
        const angle = (idx / Math.max(children.length, 1)) * Math.PI * 2 - Math.PI / 2;
        const x = cx + Math.cos(angle) * rx;
        const y = cy + Math.sin(angle) * ry;
        const isMatched = map.matched_node_id === child.id;
        const isDone = child.state === "done";
        const short = child.text.length > 16 ? `${child.text.slice(0, 15)}…` : child.text;
        return (
          <g key={child.id}>
            <path
              d={`M ${cx} ${cy} Q ${(cx + x) / 2} ${cy} ${x} ${y}`}
              fill="none"
              stroke={isMatched ? "#6366f1" : "var(--border-strong)"}
              strokeWidth={isMatched ? 1.8 : 1.2}
            />
            <rect
              x={x - 42}
              y={y - 11}
              width={84}
              height={22}
              rx={11}
              fill={isMatched ? "rgba(99,102,241,0.22)" : isDone ? "rgba(52,211,153,0.12)" : "var(--bg-card)"}
              stroke={isMatched ? "#6366f1" : isDone ? "#34d399" : "var(--border-strong)"}
              strokeWidth={isMatched ? 1.8 : 1.1}
            />
            <text
              x={x}
              y={y + 3}
              textAnchor="middle"
              fontSize={8.5}
              fill="var(--text-primary)"
              fontFamily="var(--font-sans)"
            >
              {short}
            </text>
          </g>
        );
      })}
      <rect
        x={cx - 56}
        y={cy - 15}
        width={112}
        height={30}
        rx={15}
        fill="var(--accent-indigo)"
        stroke="var(--accent-indigo-border)"
        strokeWidth={1.5}
      />
      <text
        x={cx}
        y={cy + 3.5}
        textAnchor="middle"
        fontSize={9.5}
        fontWeight={600}
        fill="#ffffff"
        fontFamily="var(--font-sans)"
      >
        {rootLabel}
      </text>
    </svg>
  );
}

function MiniJournalGraphSvg({
  entry,
  onClickRef,
}: {
  entry: GraphSearchJournalHit;
  onClickRef: (id: number) => void;
}) {
  const neighbors = entry.linked.slice(0, 6);
  const cx = 180;
  const cy = 72;
  const rx = 122;
  const ry = 46;
  return (
    <svg viewBox="0 0 360 144" width="100%" height="144" role="img" aria-label={`Journal #${entry.id} graph preview`}>
      {neighbors.map((nb, idx) => {
        const angle = (idx / Math.max(neighbors.length, 1)) * Math.PI * 2 - Math.PI / 2;
        const x = cx + Math.cos(angle) * rx;
        const y = cy + Math.sin(angle) * ry;
        return (
          <g key={`${nb.id}-${idx}`} style={{ cursor: "pointer" }} onClick={() => onClickRef(nb.id)}>
            <line x1={cx} y1={cy} x2={x} y2={y} stroke="var(--border-strong)" strokeWidth={1.3} />
            <rect
              x={x - 30}
              y={y - 11}
              width={60}
              height={22}
              rx={11}
              fill="var(--bg-card)"
              stroke="var(--accent-indigo-border)"
              strokeWidth={1.2}
            />
            <text
              x={x}
              y={y + 3}
              textAnchor="middle"
              fontSize={9.5}
              fill="var(--accent-indigo)"
              fontFamily="var(--font-mono)"
            >
              #{nb.id}
            </text>
          </g>
        );
      })}
      <rect
        x={cx - 42}
        y={cy - 15}
        width={84}
        height={30}
        rx={15}
        fill="var(--accent-indigo)"
      />
      <text
        x={cx}
        y={cy + 4}
        textAnchor="middle"
        fontSize={10.5}
        fontWeight={700}
        fill="#ffffff"
        fontFamily="var(--font-mono)"
      >
        #{entry.id}
      </text>
      {neighbors.length === 0 && (
        <text
          x={cx}
          y={cy + 36}
          textAnchor="middle"
          fontSize={10}
          fill="var(--text-muted)"
          fontFamily="var(--font-sans)"
        >
          No linked entries yet
        </text>
      )}
    </svg>
  );
}

export function CommandPalette({
  open,
  chats,
  resolvedTheme,
  bridgeCtx,
  onClose,
  onNavigate,
  onFocusDashboard,
  onInsertRef,
  onOpenSettingsSection,
  onSelectChat,
  onNewChat,
  onOpenProject,
  onToggleTheme,
}: Props) {
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState<GraphSearchScope>("all");
  const [selectedIdx, setSelectedIdx] = useState(0);
  const [searching, setSearching] = useState(false);
  const [graphData, setGraphData] = useState<GraphSearchResult | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const reqSeqRef = useRef(0);

  useEffect(() => {
    if (open) {
      setQuery("");
      setScope("all");
      setSelectedIdx(0);
      setTimeout(() => inputRef.current?.focus(), 0);
    }
  }, [open]);

  // Live debounced project graph search via Rust desktop-bridge
  useEffect(() => {
    if (!open || !bridgeCtx?.data_dir || !bridgeCtx?.root) {
      setGraphData(null);
      setSearching(false);
      return;
    }
    const seq = ++reqSeqRef.current;
    setSearching(true);
    const delay = query.trim().length === 0 ? 0 : 90;
    const timer = setTimeout(() => {
      void searchProjectGraph(bridgeCtx, query, scope, 20).then((res) => {
        if (reqSeqRef.current !== seq) return;
        setGraphData(res);
        setSearching(false);
      });
    }, delay);
    return () => clearTimeout(timer);
  }, [open, query, scope, bridgeCtx?.data_dir, bridgeCtx?.root]);

  const localItems = useMemo<PaletteItem[]>(() => {
    const list: PaletteItem[] = [
      {
        id: "act:new-chat",
        kind: "action",
        group: "Actions",
        label: "New Chat",
        hint: "⌘N",
        Icon: Plus,
        onSelect: onNewChat,
      },
      {
        id: "act:open-project",
        kind: "action",
        group: "Actions",
        label: "Open Project Folder…",
        hint: ".harness",
        Icon: FolderOpen,
        onSelect: onOpenProject,
      },
      {
        id: "act:toggle-theme",
        kind: "action",
        group: "Actions",
        label: resolvedTheme === "dark" ? "Switch to Daylight Light Theme" : "Switch to Matte Graphite Dark Theme",
        hint: "Theme",
        Icon: resolvedTheme === "dark" ? Sun : Moon,
        onSelect: onToggleTheme,
      },
      { id: "nav:chat", kind: "view", group: "Views", label: "Chat Workspace", hint: "View", Icon: MessageSquare, onSelect: () => onNavigate("chat") },
      { id: "nav:updates", kind: "view", group: "Views", label: "Updates & 3D Knowledge Graph", hint: "Dashboard", Icon: Share2, onSelect: () => onNavigate("updates") },
      { id: "nav:journal", kind: "view", group: "Views", label: "Project Journal", hint: "Dashboard", Icon: BookOpen, onSelect: () => onNavigate("journal") },
      { id: "nav:mindmaps", kind: "view", group: "Views", label: "Mind Maps & 3D Galaxy", hint: "Dashboard", Icon: Network, onSelect: () => onNavigate("mindmaps") },
      { id: "nav:flowcharts", kind: "view", group: "Views", label: "Flowcharts Canvas", hint: "Dashboard", Icon: GitBranch, onSelect: () => onNavigate("flowcharts") },
      { id: "nav:games", kind: "view", group: "Views", label: "Agent Games & Arena", hint: "Dashboard", Icon: Gamepad2, onSelect: () => onNavigate("games") },
      { id: "nav:agents", kind: "view", group: "Views", label: "Live Agents", hint: "Dashboard", Icon: Bot, onSelect: () => onNavigate("agents") },
    ];

    for (const c of chats.slice(0, 16)) {
      list.push({
        id: `chat:${c.id}`,
        kind: "chat",
        group: "Chats",
        label: c.title,
        hint: c.live ? "Live" : c.model,
        Icon: MessageSquare,
        onSelect: () => {
          onNavigate("chat");
          onSelectChat(c.id);
        },
      });
    }

    for (const sec of SETTINGS_SECTIONS) {
      list.push({
        id: `settings:${sec}`,
        kind: "settings",
        group: "Settings",
        label: `Settings · ${sec}`,
        hint: "Control Center",
        Icon: Settings,
        onSelect: () => onOpenSettingsSection(sec),
      });
    }

    return list;
  }, [chats, resolvedTheme, onNavigate, onNewChat, onOpenProject, onOpenSettingsSection, onSelectChat, onToggleTheme]);

  const filtered = useMemo<PaletteItem[]>(() => {
    const q = query.trim().toLowerCase();
    const out: PaletteItem[] = [];

    const openDash = (kind: DashboardFocusKind, id: number, nodeId?: number) => {
      if (onFocusDashboard) {
        onFocusDashboard(kind, id, nodeId);
      } else {
        onNavigate(kind === "journal" ? "journal" : kind === "mindmap" ? "mindmaps" : kind === "flowchart" ? "flowcharts" : "updates");
      }
    };

    if (graphData?.connected) {
      if (scope === "all" || scope === "journal") {
        for (const j of graphData.journal.slice(0, scope === "journal" ? 20 : 6)) {
          const pills: Array<{ text: string; tone?: string }> = [];
          if (j.category) pills.push({ text: j.category, tone: j.category });
          for (const f of j.flags.slice(0, 2)) {
            if (f !== j.category) pills.push({ text: f, tone: f });
          }
          out.push({
            id: `journal:${j.id}`,
            kind: "journal",
            group: "JOURNAL",
            badgeId: `#${j.id}`,
            label: j.title,
            snippet: j.snippet,
            pills,
            hint: j.links_count > 0 ? `${j.links_count} links` : undefined,
            refToken: `journal#${j.id}`,
            Icon: BookOpen,
            journalHit: j,
            onSelect: () => openDash("journal", j.id),
          });
        }
      }

      if (scope === "all" || scope === "mindmaps") {
        for (const m of graphData.mindmaps.slice(0, scope === "mindmaps" ? 20 : 5)) {
          out.push({
            id: `mindmap:${m.id}`,
            kind: "mindmap",
            group: "MIND MAPS",
            badgeId: `#${m.id}`,
            label: m.title,
            snippet: m.matched_snippet || `${m.nodes_count} nodes`,
            pills: [{ text: m.closed ? "closed" : `${m.nodes_count} nodes`, tone: m.closed ? undefined : "indigo" }],
            refToken: `map#${m.id}`,
            Icon: Network,
            mapHit: m,
            onSelect: () => openDash("mindmap", m.id, m.matched_node_id ?? undefined),
          });
        }
      }

      if (scope === "all" || scope === "flowcharts") {
        for (const f of graphData.flowcharts.slice(0, scope === "flowcharts" ? 20 : 5)) {
          const doneCount = f.nodes.filter((n) => n.state === "done").length;
          out.push({
            id: `flowchart:${f.id}`,
            kind: "flowchart",
            group: "FLOWCHARTS",
            badgeId: `#${f.id}`,
            label: f.title,
            snippet: f.matched_snippet || `${f.nodes_count} nodes`,
            pills: [
              { text: `${f.nodes_count} nodes` },
              ...(doneCount > 0 ? [{ text: `${doneCount} done`, tone: "done" }] : []),
            ],
            refToken: `flowchart#${f.id}`,
            Icon: GitBranch,
            mapHit: f,
            onSelect: () => openDash("flowchart", f.id, f.matched_node_id ?? undefined),
          });
        }
      }

      if (scope === "all" || scope === "graph") {
        for (const gn of graphData.graph_nodes.slice(0, scope === "graph" ? 20 : 5)) {
          const parentBadge = gn.map_id ? `Map #${gn.map_id}` : gn.map_title;
          out.push({
            id: `gnode:${gn.map_kind}:${gn.map_id ?? "j"}:${gn.id}`,
            kind: "graph_node",
            group: "GRAPH NODES",
            badgeId: gn.map_kind === "journal" ? `#${gn.id}` : `Node #${gn.id}`,
            label: gn.text || `${gn.kind} #${gn.id}`,
            snippet: parentBadge,
            pills: [{ text: gn.kind, tone: "indigo" }],
            hint: gn.refs.length > 0 ? `#${gn.refs[0]}` : undefined,
            refToken: gn.map_kind === "journal" ? `journal#${gn.id}` : gn.map_id ? `map#${gn.map_id}` : `#${gn.id}`,
            Icon: Share2,
            nodeHit: gn,
            onSelect: () => {
              if (gn.map_kind === "journal") {
                openDash("journal", gn.id);
              } else if (gn.map_id) {
                openDash(gn.map_kind === "flowchart" ? "flowchart" : "mindmap", gn.map_id, gn.id);
              } else {
                openDash("graph", gn.id);
              }
            },
          });
        }
      }
    }

    const wantLocal = scope === "all" || scope === "chats" || scope === "settings";
    if (wantLocal) {
      const localFiltered = localItems.filter((it) => {
        if (scope === "chats" && it.kind !== "chat") return false;
        if (scope === "settings" && it.kind !== "settings") return false;
        if (!q) return scope !== "all" || out.length < 6;
        return (
          it.label.toLowerCase().includes(q) ||
          it.group.toLowerCase().includes(q) ||
          (it.hint ?? "").toLowerCase().includes(q)
        );
      });
      out.push(...localFiltered.slice(0, scope === "all" ? 10 : 20));
    }

    return out;
  }, [graphData, localItems, query, scope, onFocusDashboard, onNavigate]);

  useEffect(() => {
    setSelectedIdx(0);
  }, [query, scope]);

  if (!open) return null;

  const selectedItem = filtered[selectedIdx] ?? filtered[0];

  const runSelected = (item: PaletteItem | undefined) => {
    if (!item) return;
    onClose();
    item.onSelect();
  };

  const triggerInsertRef = (token: string | undefined) => {
    if (!token || !onInsertRef) return;
    onInsertRef(token);
    onClose();
  };

  const scopeCount = (id: GraphSearchScope): number | undefined => {
    if (id === "graph") return graphData?.counts.graph;
    if (id === "journal") return graphData?.counts.journal;
    if (id === "mindmaps") return graphData?.counts.mindmaps;
    if (id === "flowcharts") return graphData?.counts.flowcharts;
    if (id === "chats") return chats.length;
    if (id === "settings") return SETTINGS_SECTIONS.length;
    return undefined;
  };

  const totalGraphHits =
    (graphData?.counts.journal ?? 0) +
    (graphData?.counts.mindmaps ?? 0) +
    (graphData?.counts.flowcharts ?? 0) +
    (graphData?.counts.graph ?? 0);

  return (
    <div
      className="palette-backdrop"
      role="dialog"
      aria-label="Command Palette"
      onClick={onClose}
    >
      <div className="palette-panel" onClick={(e) => e.stopPropagation()}>
        {/* 1. Search Input Header */}
        <div className="palette-input-row">
          <Search size={16} color="var(--accent-indigo)" style={{ flexShrink: 0 }} />
          <input
            ref={inputRef}
            className="palette-input"
            aria-label="Search commands, chats, maps, settings, journal, graph"
            placeholder="Search project graph, #id, journal, mind maps, flowcharts, chats…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              } else if (e.key === "Tab") {
                e.preventDefault();
                const idx = SCOPES.findIndex((s) => s.id === scope);
                const next = SCOPES[(idx + (e.shiftKey ? SCOPES.length - 1 : 1)) % SCOPES.length];
                setScope(next.id);
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                setSelectedIdx((i) => Math.min(i + 1, Math.max(0, filtered.length - 1)));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setSelectedIdx((i) => Math.max(i - 1, 0));
              } else if (e.key === "Enter" && e.shiftKey) {
                if (selectedItem?.refToken && onInsertRef) {
                  e.preventDefault();
                  triggerInsertRef(selectedItem.refToken);
                }
              } else if (e.key === "Enter") {
                e.preventDefault();
                runSelected(selectedItem);
              }
            }}
          />
          {query && (
            <button
              type="button"
              aria-label="Clear search"
              onClick={() => {
                setQuery("");
                inputRef.current?.focus();
              }}
              style={{ padding: 3, border: "none", background: "transparent", color: "var(--text-muted)" }}
            >
              <X size={13} />
            </button>
          )}
          <span className="palette-meta-pill">
            {searching
              ? "Searching…"
              : graphData?.connected
              ? `${totalGraphHits} hits · ${graphData.elapsed_ms}ms`
              : `${filtered.length} items`}
          </span>
          <span className="kbd-hint">ESC</span>
        </div>

        {/* 2. Scope Filter Pills */}
        <div className="palette-scopes" role="tablist" aria-label="Search scopes">
          {SCOPES.map(({ id, label, Icon }) => {
            const count = scopeCount(id);
            const active = scope === id;
            return (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={active}
                className={`palette-scope-pill ${active ? "active" : ""}`}
                onClick={() => setScope(id)}
              >
                {Icon && <Icon size={11.5} />}
                <span>{label}</span>
                {typeof count === "number" && <span className="palette-scope-count">{count}</span>}
              </button>
            );
          })}
        </div>

        {/* 3. Two-Column Split Body */}
        <div className="palette-body">
          {/* Left Column: Grouped Results */}
          <div className="palette-list" role="listbox" aria-label="Command results">
            {filtered.length === 0 ? (
              <div style={{ padding: "28px 14px", textAlign: "center", fontSize: 12.5, color: "var(--text-muted)" }}>
                No matching graph nodes, journal entries, maps, or commands for “{query}”
              </div>
            ) : (
              filtered.map((item, idx) => {
                const showHeader = idx === 0 || filtered[idx - 1].group !== item.group;
                return (
                  <div key={item.id}>
                    {showHeader && <div className="palette-group-header">{item.group}</div>}
                    <button
                      type="button"
                      role="option"
                      aria-selected={idx === selectedIdx}
                      className={`palette-item ${idx === selectedIdx ? "selected" : ""}`}
                      onMouseEnter={() => setSelectedIdx(idx)}
                      onClick={() => runSelected(item)}
                    >
                      <div className="palette-item-top">
                        <span className="palette-item-title">
                          <item.Icon size={13.5} color="var(--text-muted)" style={{ flexShrink: 0 }} />
                          {item.badgeId && <span className="palette-id-badge">{item.badgeId}</span>}
                          <span className="palette-item-title-text">{item.label}</span>
                        </span>
                        <span style={{ display: "inline-flex", alignItems: "center", gap: 4, flexShrink: 0 }}>
                          {item.pills?.slice(0, 2).map((p, pi) => (
                            <span key={pi} className={`palette-mini-pill ${p.tone ?? ""}`}>
                              {p.text}
                            </span>
                          ))}
                          {item.hint && <span className="kbd-hint">{item.hint}</span>}
                        </span>
                      </div>
                      {item.snippet && <div className="palette-snippet">{item.snippet}</div>}
                    </button>
                  </div>
                );
              })
            )}
          </div>

          {/* Right Column: Live Visual Preview Pane */}
          <div className="palette-preview" aria-label="Result preview">
            {!selectedItem ? (
              <div style={{ margin: "auto", textAlign: "center", fontSize: 12.5, color: "var(--text-muted)" }}>
                Select a journal entry, mind map, flowchart, or graph node to preview it live.
              </div>
            ) : selectedItem.mapHit ? (
              <>
                <div className="palette-preview-head">
                  <span className="palette-mini-pill indigo">
                    {selectedItem.mapHit.kind === "flowchart" ? "FLOWCHART" : "MIND MAP"} #{selectedItem.mapHit.id}
                  </span>
                  <span className={`palette-mini-pill ${selectedItem.mapHit.closed ? "" : "verified"}`}>
                    {selectedItem.mapHit.closed ? "Closed" : "Active"}
                  </span>
                  <span className="palette-mini-pill">{selectedItem.mapHit.nodes_count} nodes</span>
                </div>
                <h3 className="palette-preview-title">{selectedItem.mapHit.title}</h3>
                <div className="palette-preview-svg-card">
                  <MiniMapSvg map={selectedItem.mapHit} />
                </div>
                {selectedItem.mapHit.refs.length > 0 && (
                  <div style={{ display: "flex", flexDirection: "column", gap: 5 }}>
                    <div style={{ fontSize: 11, fontWeight: 600, color: "var(--text-muted)" }}>
                      Linked Journal Entries
                    </div>
                    <div className="palette-ref-row">
                      {selectedItem.mapHit.refs.slice(0, 8).map((refId) => (
                        <button
                          key={refId}
                          type="button"
                          className="palette-ref-chip"
                          onClick={() => setQuery(`#${refId}`)}
                        >
                          #{refId}
                        </button>
                      ))}
                    </div>
                  </div>
                )}
                <div className="palette-preview-actions">
                  <button type="button" className="primary" onClick={() => runSelected(selectedItem)}>
                    Open in Dashboard <ArrowUpRight size={13} />
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      onClose();
                      if (onFocusDashboard) onFocusDashboard("graph", selectedItem.mapHit!.id);
                      else onNavigate("updates");
                    }}
                  >
                    <Share2 size={12.5} /> 3D Graph
                  </button>
                  {onInsertRef && (
                    <button
                      type="button"
                      onClick={() => triggerInsertRef(selectedItem.refToken)}
                    >
                      <Hash size={12.5} /> Insert #{selectedItem.mapHit.id}
                    </button>
                  )}
                </div>
              </>
            ) : selectedItem.journalHit ? (
              <>
                <div className="palette-preview-head">
                  <span className="palette-mini-pill indigo">JOURNAL #{selectedItem.journalHit.id}</span>
                  <span className="palette-mini-pill">{selectedItem.journalHit.category}</span>
                  {selectedItem.journalHit.flags.slice(0, 2).map((f) => (
                    <span key={f} className={`palette-mini-pill ${f}`}>
                      {f}
                    </span>
                  ))}
                </div>
                <h3 className="palette-preview-title">{selectedItem.journalHit.title}</h3>
                <p className="palette-preview-excerpt">{selectedItem.journalHit.body}</p>
                <div className="palette-preview-svg-card">
                  <MiniJournalGraphSvg
                    entry={selectedItem.journalHit}
                    onClickRef={(refId) => setQuery(`#${refId}`)}
                  />
                </div>
                {selectedItem.journalHit.tags.length > 0 && (
                  <div className="palette-ref-row">
                    {selectedItem.journalHit.tags.slice(0, 6).map((t) => (
                      <span key={t} className="palette-mini-pill">
                        {t}
                      </span>
                    ))}
                  </div>
                )}
                <div className="palette-preview-actions">
                  <button type="button" className="primary" onClick={() => runSelected(selectedItem)}>
                    Open in Journal <ArrowUpRight size={13} />
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      onClose();
                      if (onFocusDashboard) onFocusDashboard("graph", selectedItem.journalHit!.id);
                      else onNavigate("updates");
                    }}
                  >
                    <Share2 size={12.5} /> Focus in 3D Graph
                  </button>
                  {onInsertRef && (
                    <button
                      type="button"
                      onClick={() => triggerInsertRef(`journal#${selectedItem.journalHit!.id}`)}
                    >
                      <Hash size={12.5} /> Insert #{selectedItem.journalHit.id}
                    </button>
                  )}
                </div>
              </>
            ) : selectedItem.nodeHit ? (
              <>
                <div className="palette-preview-head">
                  <span className="palette-mini-pill indigo">
                    {selectedItem.nodeHit.map_kind === "journal" ? "LINKED ENTRY" : "GRAPH NODE"} #{selectedItem.nodeHit.id}
                  </span>
                  <span className="palette-mini-pill">{selectedItem.nodeHit.kind}</span>
                  {selectedItem.nodeHit.map_id && (
                    <span className="palette-mini-pill">Map #{selectedItem.nodeHit.map_id}</span>
                  )}
                </div>
                <h3 className="palette-preview-title">{selectedItem.nodeHit.text}</h3>
                <p className="palette-preview-excerpt">{selectedItem.nodeHit.map_title}</p>
                {selectedItem.nodeHit.refs.length > 0 && (
                  <div className="palette-ref-row">
                    {selectedItem.nodeHit.refs.slice(0, 8).map((refId) => (
                      <button
                        key={refId}
                        type="button"
                        className="palette-ref-chip"
                        onClick={() => setQuery(`#${refId}`)}
                      >
                        #{refId}
                      </button>
                    ))}
                  </div>
                )}
                <div className="palette-preview-actions">
                  <button type="button" className="primary" onClick={() => runSelected(selectedItem)}>
                    Open in Dashboard <ArrowUpRight size={13} />
                  </button>
                  {onInsertRef && (
                    <button
                      type="button"
                      onClick={() => triggerInsertRef(selectedItem.refToken)}
                    >
                      <Hash size={12.5} /> Insert {selectedItem.refToken}
                    </button>
                  )}
                </div>
              </>
            ) : (
              <div style={{ display: "flex", flexDirection: "column", gap: 10, height: "100%" }}>
                <div className="palette-preview-head">
                  <span className="palette-mini-pill indigo">{selectedItem.group.toUpperCase()}</span>
                  {selectedItem.hint && <span className="palette-mini-pill">{selectedItem.hint}</span>}
                </div>
                <h3 className="palette-preview-title" style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <selectedItem.Icon size={16} color="var(--accent-indigo)" />
                  <span>{selectedItem.label}</span>
                </h3>
                <p className="palette-preview-excerpt">
                  Press Enter to jump directly to {selectedItem.label}.
                </p>
                <div className="palette-preview-actions">
                  <button type="button" className="primary" onClick={() => runSelected(selectedItem)}>
                    <CornerDownLeft size={13} /> Open
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>

        {/* 4. Compact Footer Bar */}
        <div className="palette-footer">
          <div className="palette-footer-keys">
            <span>↑↓ Navigate</span>
            <span>·</span>
            <span>Tab Scope</span>
            <span>·</span>
            <span>↵ Open</span>
            <span>·</span>
            <span>⇧↵ Insert #ref</span>
            <span>·</span>
            <span>Esc Close</span>
          </div>
          <span>Project Knowledge Graph</span>
        </div>
      </div>
    </div>
  );
}
