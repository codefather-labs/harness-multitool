import { useEffect, useMemo, useRef, useState } from "react";
import {
  BookOpen,
  Bot,
  FolderOpen,
  Gamepad2,
  GitBranch,
  MessageSquare,
  Moon,
  Network,
  Plus,
  Search,
  Settings,
  Share2,
  Sun,
} from "lucide-react";
import type { ChatSession } from "../lib/ipc";
import type { AppView } from "../App";
import { SETTINGS_SECTIONS, type SettingsSection } from "./SettingsCenter";

interface PaletteItem {
  id: string;
  group: string;
  label: string;
  hint?: string;
  Icon: typeof Search;
  onSelect: () => void;
}

interface Props {
  open: boolean;
  chats: ChatSession[];
  resolvedTheme: "dark" | "light";
  onClose: () => void;
  onNavigate: (view: AppView) => void;
  onOpenSettingsSection: (section: SettingsSection) => void;
  onSelectChat: (chatId: string) => void;
  onNewChat: () => void;
  onOpenProject: () => void;
  onToggleTheme: () => void;
}

export function CommandPalette({
  open,
  chats,
  resolvedTheme,
  onClose,
  onNavigate,
  onOpenSettingsSection,
  onSelectChat,
  onNewChat,
  onOpenProject,
  onToggleTheme,
}: Props) {
  const [query, setQuery] = useState("");
  const [selectedIdx, setSelectedIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setSelectedIdx(0);
      setTimeout(() => inputRef.current?.focus(), 0);
    }
  }, [open]);

  const items = useMemo<PaletteItem[]>(() => {
    const list: PaletteItem[] = [
      {
        id: "act:new-chat",
        group: "Actions",
        label: "New Chat",
        hint: "⌘N",
        Icon: Plus,
        onSelect: onNewChat,
      },
      {
        id: "act:open-project",
        group: "Actions",
        label: "Open Project Folder…",
        hint: ".harness",
        Icon: FolderOpen,
        onSelect: onOpenProject,
      },
      {
        id: "act:toggle-theme",
        group: "Actions",
        label: resolvedTheme === "dark" ? "Switch to Daylight Light Theme" : "Switch to Matte Graphite Dark Theme",
        hint: "Theme",
        Icon: resolvedTheme === "dark" ? Sun : Moon,
        onSelect: onToggleTheme,
      },
      { id: "nav:chat", group: "Views", label: "Chat Workspace", hint: "View", Icon: MessageSquare, onSelect: () => onNavigate("chat") },
      { id: "nav:updates", group: "Views", label: "Updates & 3D Knowledge Graph", hint: "Dashboard", Icon: Share2, onSelect: () => onNavigate("updates") },
      { id: "nav:journal", group: "Views", label: "Project Journal", hint: "Dashboard", Icon: BookOpen, onSelect: () => onNavigate("journal") },
      { id: "nav:mindmaps", group: "Views", label: "Mind Maps & 3D Galaxy", hint: "Dashboard", Icon: Network, onSelect: () => onNavigate("mindmaps") },
      { id: "nav:flowcharts", group: "Views", label: "Flowcharts Canvas", hint: "Dashboard", Icon: GitBranch, onSelect: () => onNavigate("flowcharts") },
      { id: "nav:games", group: "Views", label: "Agent Games & Arena", hint: "Dashboard", Icon: Gamepad2, onSelect: () => onNavigate("games") },
      { id: "nav:agents", group: "Views", label: "Live Agents", hint: "Dashboard", Icon: Bot, onSelect: () => onNavigate("agents") },
    ];

    for (const c of chats.slice(0, 12)) {
      list.push({
        id: `chat:${c.id}`,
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
        group: "Settings",
        label: `Settings · ${sec}`,
        hint: "Control Center",
        Icon: Settings,
        onSelect: () => onOpenSettingsSection(sec),
      });
    }

    return list;
  }, [chats, resolvedTheme, onNavigate, onNewChat, onOpenProject, onOpenSettingsSection, onSelectChat, onToggleTheme]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return items.slice(0, 14);
    return items
      .filter((it) => it.label.toLowerCase().includes(q) || it.group.toLowerCase().includes(q) || (it.hint ?? "").toLowerCase().includes(q))
      .slice(0, 16);
  }, [items, query]);

  useEffect(() => {
    setSelectedIdx(0);
  }, [query]);

  if (!open) return null;

  const runSelected = (item: PaletteItem | undefined) => {
    if (!item) return;
    onClose();
    item.onSelect();
  };

  return (
    <div
      className="palette-backdrop"
      role="dialog"
      aria-label="Command Palette"
      onClick={onClose}
    >
      <div className="palette-panel" onClick={(e) => e.stopPropagation()}>
        <div className="palette-input-row">
          <Search size={15} color="var(--text-muted)" />
          <input
            ref={inputRef}
            className="palette-input"
            aria-label="Search commands, chats, maps, settings"
            placeholder="Jump to chat, dashboard tab, or settings…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                setSelectedIdx((i) => Math.min(i + 1, Math.max(0, filtered.length - 1)));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setSelectedIdx((i) => Math.max(i - 1, 0));
              } else if (e.key === "Enter") {
                e.preventDefault();
                runSelected(filtered[selectedIdx]);
              }
            }}
          />
          <span className="kbd-hint">ESC</span>
        </div>

        <div className="palette-list" role="listbox" aria-label="Command results">
          {filtered.length === 0 ? (
            <div style={{ padding: "18px 12px", textAlign: "center", fontSize: 12.5, color: "var(--text-muted)" }}>
              No matching commands for “{query}”
            </div>
          ) : (
            filtered.map((item, idx) => (
              <button
                key={item.id}
                type="button"
                role="option"
                aria-selected={idx === selectedIdx}
                className={`palette-item ${idx === selectedIdx ? "selected" : ""}`}
                onMouseEnter={() => setSelectedIdx(idx)}
                onClick={() => runSelected(item)}
              >
                <span style={{ display: "inline-flex", alignItems: "center", gap: 9, minWidth: 0 }}>
                  <item.Icon size={14} color="var(--text-muted)" style={{ flexShrink: 0 }} />
                  <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {item.label}
                  </span>
                </span>
                <span style={{ display: "inline-flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                  <span style={{ fontSize: 11, color: "var(--text-muted)" }}>{item.group}</span>
                  {item.hint && <span className="kbd-hint">{item.hint}</span>}
                </span>
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
