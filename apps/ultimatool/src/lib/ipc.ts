import { invoke } from "@tauri-apps/api/core";

export type AdapterKind = "Antigravity" | "Claude Code" | "Codex" | "OpenCode" | "Ollama";
export type ActiveMode = "chat" | "plan" | "debug";
export type HookScope = "session" | "project" | "global";
export type HookEventKind = "pre-message" | "post-message";
export type VerifyPhaseKind = "pending" | "spawning" | "in_review" | "rework_requested" | "approved";

export type InboundKind =
  | "telegram"
  | "voice"
  | "agent"
  | "callback"
  | "hook"
  | "protocol"
  | "reminder"
  | "game"
  | "system";

export interface OpenedProject {
  root: string;
  name: string;
  exists: boolean;
  has_harness: boolean;
  has_journal: boolean;
  has_maps: boolean;
  has_hooks: boolean;
  has_protocols: boolean;
}

export interface MessageHookItem {
  name: string;
  scope: HookScope;
  event: HookEventKind;
  protocol?: string;
  text?: string;
  continue_turn?: boolean;
  enabled?: boolean;
}

export interface ChatMessage {
  id: string;
  role: "user" | "assistant" | "system";
  time: string;
  text: string;
  meta?: string;
}

export interface ChatSession {
  id: string;
  sessionId?: string;
  nick?: string;
  title: string;
  projectRoot?: string;
  adapter: AdapterKind;
  model: string;
  mode: ActiveMode;
  messages: ChatMessage[];
  loaded?: boolean;
}

export interface ProjectSessionSummary {
  id: string;
  title: string;
  nick?: string;
  model?: string;
  last_ms: number;
  size_bytes: number;
}

export interface JournalItem {
  id: number;
  category: string;
  title: string;
  body: string;
  flags: string[];
  status: "pending" | "in_progress" | "verified";
  tags: string[];
}

export interface GraphNode {
  id: number;
  kind: string;
  text: string;
  state: "open" | "done" | "dropped";
  refs: number[];
  x: number;
  y: number;
}

export interface GraphEdge {
  from: number;
  to: number;
  label?: string;
}

export interface GraphMapSummary {
  id: number;
  kind: "flowchart" | "mindmap";
  title: string;
  nodes: GraphNode[];
  edges: GraphEdge[];
}

export interface VerifierGateStatus {
  active: boolean;
  flowchart?: number;
  todo?: number;
  phase: VerifyPhaseKind;
  round: number;
  verifier_nick?: string;
  protocol?: string;
  criteria?: string;
  defects?: string;
}

export interface DaemonStatus {
  connected: boolean;
  address?: string;
  version?: string;
}

export interface ToastItem {
  id: string;
  kind: InboundKind;
  title: string;
  text: string;
}

export interface BridgeContext {
  data_dir: string;
  root: string;
  session_id?: string;
}

export const ADAPTER_MODELS: Record<AdapterKind, string> = {
  Antigravity: "Gemini Pro",
  "Claude Code": "Claude Sonnet",
  Codex: "GPT-5",
  OpenCode: "OpenCode Default",
  Ollama: "Local Ollama",
};

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function invokeBridge<T>(command: string, args?: Record<string, unknown>): Promise<T | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<T>(command, args);
  } catch {
    return null;
  }
}

export async function getDefaultDataDir(): Promise<string> {
  const res = await invokeBridge<string>("default_data_dir");
  return res ?? "";
}

export async function pickProjectFolder(): Promise<OpenedProject | null> {
  return invokeBridge<OpenedProject>("pick_project_folder");
}

export async function inspectProject(root: string): Promise<OpenedProject> {
  const res = await invokeBridge<OpenedProject>("inspect_project", { root });
  if (res) return res;
  const trimmed = root.trim().replace(/[\\/]+$/, "");
  const name = trimmed.split(/[\\/]/).filter(Boolean).pop() || trimmed || "project";
  return {
    root: trimmed,
    name,
    exists: Boolean(trimmed),
    has_harness: false,
    has_journal: false,
    has_maps: false,
    has_hooks: false,
    has_protocols: false,
  };
}

export async function fetchDaemonStatus(dataDir: string): Promise<DaemonStatus> {
  if (!dataDir) return { connected: false };
  const res = await invokeBridge<{ connected?: boolean; address?: string; version?: string }>("daemon_status", {
    dataDir,
  });
  return {
    connected: Boolean(res?.connected),
    address: res?.address,
    version: res?.version,
  };
}

export interface DashboardSnapshot {
  connected: boolean;
  pending: JournalItem[];
  inProgress: JournalItem[];
  verified: JournalItem[];
  mapsCount: number;
  monitorsCount: number;
  verifierGate?: VerifierGateStatus;
}

function normalizeEntry(raw: Record<string, unknown>, status: JournalItem["status"]): JournalItem {
  const body = String(raw.body ?? "");
  const firstLine = body.split("\n")[0]?.slice(0, 120) || `Entry #${raw.id ?? ""}`;
  return {
    id: Number(raw.id ?? 0),
    category: String(raw.category ?? "note"),
    title: firstLine,
    body,
    flags: Array.isArray(raw.flags) ? raw.flags.map(String) : [],
    status,
    tags: Array.isArray(raw.tags) ? raw.tags.map(String) : [],
  };
}

export async function fetchDashboardSnapshot(ctx: BridgeContext): Promise<DashboardSnapshot> {
  const raw = await invokeBridge<Record<string, unknown>>("project_dashboard_snapshot", { ctx });
  if (!raw || raw.connected !== true) {
    return { connected: false, pending: [], inProgress: [], verified: [], mapsCount: 0, monitorsCount: 0 };
  }
  const kanban = (raw.kanban as Record<string, unknown[]>) ?? {};
  const kpis = (raw.kpis as Record<string, number>) ?? {};
  const vg = raw.verifier_gate as VerifierGateStatus | undefined;
  return {
    connected: true,
    pending: (kanban.pending ?? []).map((e) => normalizeEntry(e as Record<string, unknown>, "pending")),
    inProgress: (kanban.in_progress ?? []).map((e) => normalizeEntry(e as Record<string, unknown>, "in_progress")),
    verified: (kanban.verified ?? []).map((e) => normalizeEntry(e as Record<string, unknown>, "verified")),
    mapsCount: Number(kpis.maps_count ?? 0),
    monitorsCount: Number(kpis.active_monitors ?? 0),
    verifierGate: vg?.active ? vg : undefined,
  };
}

export async function fetchGraphMaps(ctx: BridgeContext): Promise<GraphMapSummary[]> {
  const raw = await invokeBridge<Record<string, unknown>>("graph_snapshot", { ctx });
  if (!raw || raw.connected !== true || !Array.isArray(raw.maps)) return [];
  return (raw.maps as Record<string, unknown>[]).map((m) => ({
    id: Number(m.id ?? 0),
    kind: m.kind === "mindmap" ? "mindmap" : "flowchart",
    title: String(m.title ?? `Map #${m.id ?? 0}`),
    nodes: Array.isArray(m.nodes)
      ? (m.nodes as Record<string, unknown>[]).map((n, idx) => ({
          id: Number(n.id ?? idx + 1),
          kind: String(n.kind ?? "process"),
          text: String(n.text ?? ""),
          state: n.state === "done" ? "done" : n.state === "dropped" ? "dropped" : "open",
          refs: Array.isArray(n.refs) ? n.refs.map(Number) : [],
          x: 40 + (idx % 4) * 210,
          y: 60 + Math.floor(idx / 4) * 100,
        }))
      : [],
    edges: Array.isArray(m.edges)
      ? (m.edges as Record<string, unknown>[]).map((e) => ({
          from: Number(e.from ?? 0),
          to: Number(e.to ?? 0),
          label: e.label ? String(e.label) : undefined,
        }))
      : [],
  }));
}

export async function fetchHooks(ctx: BridgeContext): Promise<MessageHookItem[]> {
  const raw = await invokeBridge<{ hooks?: MessageHookItem[] }>("hooks_list", { ctx });
  return Array.isArray(raw?.hooks) ? raw.hooks : [];
}

export async function createHookBridge(ctx: BridgeContext, hook: MessageHookItem): Promise<boolean> {
  const res = await invokeBridge<{ ok?: boolean }>("hooks_create", {
    ctx,
    req: {
      name: hook.name,
      event: hook.event,
      scope: hook.scope,
      protocol: hook.protocol ?? null,
      text: hook.text ?? null,
      continue_turn: Boolean(hook.continue_turn),
    },
  });
  return Boolean(res?.ok);
}

export async function deleteHookBridge(ctx: BridgeContext, name: string, scope: HookScope): Promise<boolean> {
  const res = await invokeBridge<{ ok?: boolean }>("hooks_delete", { ctx, name, scope });
  return Boolean(res?.ok);
}

export function inferAdapterFromModel(model?: string): AdapterKind {
  const m = (model ?? "").toLowerCase();
  if (m.includes("claude")) return "Claude Code";
  if (m.includes("gpt") || m.includes("codex") || m.includes("o3") || m.includes("o4")) return "Codex";
  if (m.includes("opencode")) return "OpenCode";
  if (m.includes("ollama") || m.includes("llama") || m.includes("qwen") || m.includes("deepseek")) return "Ollama";
  return "Antigravity";
}

function formatMsTime(ms?: number): string {
  if (!ms || ms <= 0) return "";
  try {
    return new Date(ms).toTimeString().slice(0, 5);
  } catch {
    return "";
  }
}

export async function fetchProjectSessions(ctx: BridgeContext): Promise<ProjectSessionSummary[]> {
  const raw = await invokeBridge<{ sessions?: ProjectSessionSummary[] }>("project_sessions", { ctx });
  return Array.isArray(raw?.sessions) ? raw.sessions : [];
}

export async function fetchProjectSessionMessages(
  ctx: BridgeContext,
  sessionId: string,
  limit = 150
): Promise<ChatMessage[]> {
  const raw = await invokeBridge<{
    messages?: Array<{ id?: string; role?: string; content?: string; label?: string; at_ms?: number }>;
  }>("project_session_messages", { ctx, sessionId, limit });
  if (!Array.isArray(raw?.messages)) return [];
  return raw.messages.map((m, idx) => ({
    id: String(m.id ?? `msg-${idx}`),
    role: m.role === "user" ? "user" : m.role === "assistant" ? "assistant" : "system",
    time: formatMsTime(m.at_ms),
    text: String(m.content ?? ""),
    meta: m.label ? String(m.label) : undefined,
  }));
}

export function createEmptyChat(projectRoot?: string): ChatSession {
  return {
    id: `chat-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    title: "New Chat",
    projectRoot,
    adapter: "Antigravity",
    model: ADAPTER_MODELS.Antigravity,
    mode: "chat",
    messages: [],
  };
}
