import { invoke } from "@tauri-apps/api/core";

export type AdapterKind = "Antigravity" | "Claude Code" | "Codex" | "OpenCode" | "Ollama";
export type ActiveMode = "chat" | "research" | "plan" | "debug";
export type HookScope = "session" | "project" | "global";
export type HookEventKind =
  | "on-start"
  | "on-compact"
  | "pre-message"
  | "post-message"
  | "pre-tool-call"
  | "post-tool-call"
  | "pre-cron"
  | "post-cron"
  | "pre-monitor"
  | "post-monitor"
  | "pre-callback"
  | "post-callback"
  | "pre-a2a-message"
  | "post-a2a-message";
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

export interface AttachmentItem {
  path: string;
  name: string;
  size_bytes?: number;
  is_image?: boolean;
  mime?: string;
  previewUrl?: string;
}

export interface ChatMessage {
  id: string;
  role: "user" | "assistant" | "system" | "tool" | "hook" | "callback";
  time: string;
  text: string;
  meta?: string;
  kind?: string;
  point?: string;
  outcome?: string;
  thinking?: string;
  callId?: string;
  input?: string;
  output?: string;
  status?: "running" | "done" | "error" | "denied";
  decidedBy?: string;
  mapTab?: "mindmaps" | "flowcharts";
  mapId?: number;
  attachments?: AttachmentItem[];
}

export interface LiveActivity {
  running: boolean;
  phase: "idle" | "thinking" | "typing" | "tool" | "waiting";
  active_tool?: string | null;
  live_thinking?: string | null;
  live_text?: string | null;
  usage?: {
    input?: number;
    output?: number;
    cache_read?: number;
    cost_micro_usd?: number | null;
  } | null;
}

export interface PendingAsk {
  callId: string;
  toolName: string;
  summary: string;
}

export interface ChatSession {
  id: string;
  tabId: number;
  sessionId?: string;
  nick?: string;
  title: string;
  projectRoot?: string;
  adapter: AdapterKind;
  provider?: string;
  model: string;
  mode: ActiveMode;
  messages: ChatMessage[];
  loaded?: boolean;
  live?: boolean;
  running?: boolean;
  pinned?: boolean;
  activityPhase?: LiveActivity["phase"];
  activeTool?: string;
  lastUsage?: LiveActivity["usage"];
  syncMode?: "owned" | "shared" | "live_elsewhere";
  streamingText?: string;
  thinkingText?: string;
  toolCalls?: string[];
  pendingAsk?: PendingAsk;
  error?: string;
  lastMs?: number;
}

export interface ProjectSessionSummary {
  id: string;
  title: string;
  nick?: string;
  adapter?: string;
  model?: string;
  live?: boolean;
  running?: boolean;
  last_ms: number;
  size_bytes: number;
}

export interface AuthorizedAdapter {
  adapter: string;
  models: string[];
}

export interface ChatSendResult {
  ok: boolean;
  mode?: "owned" | "shared" | "live_elsewhere";
  attached?: boolean;
  session_id?: string;
  tab_id?: number;
  error?: string;
}

export interface ChatEventEnvelope {
  seq: number;
  event: Record<string, unknown>;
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
  Antigravity: "gemini-4-neon-medium",
  "Claude Code": "claude-sonnet-4-5",
  Codex: "gpt-5.4",
  OpenCode: "opencode/big-pickle",
  Ollama: "llama3.2",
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

export function providerToAdapterKind(provider?: string, model?: string): AdapterKind {
  const p = (provider ?? "").toLowerCase();
  if (p === "agy" || p === "antigravity") return "Antigravity";
  if (p === "claude-code" || p === "anthropic") return "Claude Code";
  if (p === "codex" || p === "openai" || p === "chatgpt") return "Codex";
  if (p === "opencode") return "OpenCode";
  if (p === "ollama") return "Ollama";
  return inferAdapterFromModel(model);
}

export function formatRelativeTime(ms?: number): string {
  if (!ms || ms <= 0) return "";
  const diff = Date.now() - ms;
  if (diff < 60_000) return "now";
  const mins = Math.floor(diff / 60_000);
  if (mins < 60) return `${mins}m`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h`;
  const days = Math.floor(hrs / 24);
  return `${days}d`;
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
): Promise<{ messages: ChatMessage[]; activity: LiveActivity }> {
  const raw = await invokeBridge<{
    messages?: Array<{
      id?: string;
      call_id?: string;
      role?: string;
      content?: string;
      label?: string;
      kind?: string;
      point?: string;
      outcome?: string;
      thinking?: string;
      input?: string;
      output?: string;
      status?: string;
      decided_by?: string;
      map_tab?: string;
      map_id?: number;
      at_ms?: number;
    }>;
    activity?: LiveActivity;
  }>("project_session_messages", { ctx, sessionId, limit });
  const activity: LiveActivity = raw?.activity ?? { running: false, phase: "idle" };
  if (!Array.isArray(raw?.messages)) return { messages: [], activity };
  const messages: ChatMessage[] = raw.messages.map((m, idx) => {
    const role: ChatMessage["role"] =
      m.role === "user"
        ? "user"
        : m.role === "assistant"
          ? "assistant"
          : m.role === "tool"
            ? "tool"
            : m.role === "hook"
              ? "hook"
              : m.role === "callback"
                ? "callback"
                : "system";
    const status =
      m.status === "running" || m.status === "done" || m.status === "error" || m.status === "denied"
        ? m.status
        : undefined;
    const mapTab = m.map_tab === "mindmaps" || m.map_tab === "flowcharts" ? m.map_tab : undefined;
    return {
      id: String(m.id ?? `msg-${idx}`),
      callId: m.call_id ? String(m.call_id) : undefined,
      role,
      time: formatMsTime(m.at_ms),
      text: String(m.content ?? ""),
      meta: m.label ? String(m.label) : undefined,
      kind: m.kind ? String(m.kind) : undefined,
      point: m.point ? String(m.point) : undefined,
      outcome: m.outcome ? String(m.outcome) : undefined,
      thinking: m.thinking ? String(m.thinking) : undefined,
      input: m.input ? String(m.input) : undefined,
      output: m.output ? String(m.output) : undefined,
      status,
      decidedBy: m.decided_by ? String(m.decided_by) : undefined,
      mapTab,
      mapId: typeof m.map_id === "number" ? m.map_id : undefined,
    };
  });
  return { messages, activity };
}

export async function fetchAuthorizedModels(ctx: BridgeContext): Promise<{
  connected: boolean;
  current?: { provider?: string; model?: string };
  adapters: AuthorizedAdapter[];
}> {
  const raw = await invokeBridge<{
    connected?: boolean;
    current?: { provider?: string; model?: string };
    adapters?: Array<{ adapter?: string; models?: string[] }>;
  }>("authorized_models", { ctx });
  if (!raw || raw.connected !== true) {
    return { connected: false, adapters: [] };
  }
  const adapters: AuthorizedAdapter[] = Array.isArray(raw.adapters)
    ? raw.adapters
        .filter((a) => typeof a?.adapter === "string")
        .map((a) => ({
          adapter: String(a.adapter),
          models: Array.isArray(a.models) ? a.models.map(String) : [],
        }))
    : [];
  return { connected: true, current: raw.current, adapters };
}

export async function chatAttach(
  ctx: BridgeContext,
  tabId: number,
  sessionId: string
): Promise<ChatSendResult> {
  const res = await invokeBridge<ChatSendResult>("chat_attach", { ctx, tabId, sessionId });
  return res ?? { ok: false, error: "chat_attach unavailable" };
}

export async function chatSend(
  ctx: BridgeContext,
  req: {
    tab_id: number;
    session_id?: string;
    text: string;
    adapter?: string;
    model?: string;
    mode?: ActiveMode;
    attachments?: string[];
  }
): Promise<ChatSendResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop daemon runtime is not attached in browser preview mode." };
  }
  try {
    const res = await invoke<ChatSendResult>("chat_send", { ctx, req });
    return res ?? { ok: false, error: "No response from desktop bridge." };
  } catch (err) {
    return { ok: false, error: String(err) };
  }
}

export async function chatStop(ctx: BridgeContext, tabId: number): Promise<boolean> {
  const res = await invokeBridge<{ ok?: boolean }>("chat_stop", { ctx, tabId });
  return Boolean(res?.ok);
}

export async function chatAnswer(
  ctx: BridgeContext,
  tabId: number,
  answer: "once" | "always" | "deny"
): Promise<boolean> {
  const res = await invokeBridge<{ ok?: boolean }>("chat_answer", { ctx, tabId, answer });
  return Boolean(res?.ok);
}

export async function chatPollEvents(
  ctx: BridgeContext,
  afterSeq: number
): Promise<{ events: ChatEventEnvelope[]; last_seq: number }> {
  const raw = await invokeBridge<{ events?: ChatEventEnvelope[]; last_seq?: number }>("chat_poll_events", {
    ctx,
    afterSeq,
  });
  return {
    events: Array.isArray(raw?.events) ? raw.events : [],
    last_seq: typeof raw?.last_seq === "number" ? raw.last_seq : afterSeq,
  };
}

export interface SettingsSnapshot {
  config_path?: string | null;
  provider?: {
    provider?: string;
    model?: string;
    prompt_load?: string;
    ollama_url?: string;
    context_window?: number | null;
    delegate_own?: boolean;
    delegate_skip?: boolean;
    hooks_off?: string[];
    available_hooks?: Array<{ id: string; description: string }>;
  };
  tools?: {
    enabled?: string[];
    mcp_servers?: string[];
    mcp_off?: string[];
    chrome?: Record<string, unknown>;
    computer?: Record<string, unknown>;
  };
  policy?: {
    plan_first?: string;
    max_tokens?: number;
    max_turns?: number | null;
    max_cost_usd?: number | null;
    zero_trust?: {
      mode?: "off" | "human" | "reviewer";
      on_danger?: "escalate" | "deny";
      reviewer_provider?: string | null;
      reviewer_model?: string | null;
    };
  };
  memory?: {
    compact_at_tokens?: number | null;
    map_max_nodes?: number;
    search_max_linked?: number;
  };
  router?: {
    connected?: boolean;
    pid?: number;
    port?: string | number;
    rss_mb?: number;
    memory_ops?: number;
    socket_clients?: number;
  };
  callbacks?: { project_callbacks?: string[] };
  telegram?: {
    live?: Record<string, unknown>;
    configured?: boolean;
    node?: string;
    role?: string;
    allowed_users?: number[];
  };
  voice?: { configured?: boolean; provider?: string | null; model?: string | null; device?: string | null };
  profiles?: string[];
  active_profile?: string;
  behaviour?: {
    protocols?: Array<{ name?: string; source?: string; summary?: string }>;
    prompt_load?: string;
    on_exit?: string;
    on_loss?: string;
  };
  journal?: {
    backend?: string;
    has_sqlite?: boolean;
    has_config?: boolean;
    tracker?: string;
    tracker_place?: string;
    tracker_enabled?: boolean;
  };
  games?: { enabled?: boolean; texas_holdem?: boolean };
  team?: { remote?: string; members?: Array<{ name: string; admin: boolean }> };
  chats?: { daemon_windows?: number; daemon_busy?: number };
  pipelines?: {
    step_debug_windows?: number;
    verifier_gate?: VerifierGateStatus;
    monitors?: Array<{ id?: string; name?: string; description?: string; status?: string }>;
    retention_days?: number;
  };
}

export async function fetchSettingsSnapshot(ctx: BridgeContext): Promise<SettingsSnapshot | null> {
  return invokeBridge<SettingsSnapshot>("settings_snapshot", { ctx });
}

export interface SettingsDefaultsPatch {
  provider?: string;
  model?: string;
  prompt_load?: string;
  plan_first?: string;
  ollama_url?: string;
  context_window?: number;
  delegate_own?: boolean;
  delegate_skip?: boolean;
  max_tokens?: number;
  max_turns?: number;
  max_cost_usd?: number;
  compact_at_tokens?: number;
  map_max_nodes?: number;
  search_max_linked?: number;
  mcp_toggle?: [string, boolean];
  hooks_off?: string[];
  zero_trust_mode?: "off" | "human" | "reviewer";
  zero_trust_on_danger?: "escalate" | "deny";
  reviewer_provider?: string;
  reviewer_model?: string;
}

export interface ProjectCallbackInfo {
  name: string;
  description?: string;
  types?: string[];
  standing?: string;
  subscribed?: string;
  problem?: string | null;
  handler?: string;
}

export async function saveProviderApiKey(
  ctx: BridgeContext,
  provider: string,
  key: string
): Promise<{ ok: boolean; settings?: SettingsSnapshot }> {
  const raw = await invokeBridge<{ ok?: boolean; settings?: SettingsSnapshot }>("save_provider_api_key", {
    ctx,
    provider,
    key,
  });
  return { ok: Boolean(raw?.ok), settings: raw?.settings };
}

export async function syncMcpServers(
  ctx: BridgeContext
): Promise<{ ok: boolean; synced: number; total: number; settings?: SettingsSnapshot }> {
  const raw = await invokeBridge<{ ok?: boolean; synced?: number; total?: number; settings?: SettingsSnapshot }>(
    "sync_mcp_servers",
    { ctx }
  );
  return {
    ok: Boolean(raw?.ok),
    synced: Number(raw?.synced ?? 0),
    total: Number(raw?.total ?? 0),
    settings: raw?.settings,
  };
}

export async function installChromeBridge(
  ctx: BridgeContext
): Promise<{ ok: boolean; message: string }> {
  const raw = await invokeBridge<{ ok?: boolean; message?: string }>("install_chrome_bridge", { ctx });
  return {
    ok: Boolean(raw?.ok),
    message: raw?.message ?? "Chrome bridge install invoked.",
  };
}

export async function fetchProjectCallbacks(
  ctx: BridgeContext,
  tabId?: number
): Promise<{ callbacks: ProjectCallbackInfo[]; url?: string | null }> {
  const raw = await invokeBridge<{ callbacks?: ProjectCallbackInfo[]; url?: string | null }>(
    "project_callbacks_list",
    { ctx, tabId }
  );
  return {
    callbacks: Array.isArray(raw?.callbacks) ? raw.callbacks : [],
    url: raw?.url ?? null,
  };
}

export async function approveAndSubscribeCallback(
  ctx: BridgeContext,
  tabId: number,
  name: string,
  on: boolean,
  approve: boolean
): Promise<boolean> {
  const raw = await invokeBridge<Record<string, unknown>>("callback_approve_and_subscribe", {
    ctx,
    tabId,
    name,
    on,
    approve,
  });
  return Boolean(raw && !raw.error);
}

export async function reloadProjectCallbacks(
  ctx: BridgeContext
): Promise<{ callbacks: ProjectCallbackInfo[]; url?: string | null }> {
  const raw = await invokeBridge<{ callbacks?: ProjectCallbackInfo[]; url?: string | null }>(
    "reload_callbacks",
    { ctx }
  );
  return {
    callbacks: Array.isArray(raw?.callbacks) ? raw.callbacks : [],
    url: raw?.url ?? null,
  };
}

export interface CommsAdminSettingsPatch {
  telegram_token?: string;
  telegram_users?: number[];
  voice_provider?: string;
  voice_model?: string;
  voice_device?: string;
  on_exit?: string;
  on_loss?: string;
  games_enabled?: boolean;
  games_texas_holdem?: boolean;
  pipeline_retention_days?: number;
  journal_backend?: string;
  journal_tracker?: string;
  journal_tracker_place?: string;
  journal_tracker_enabled?: boolean;
  journal_tracker_token?: string;
}

export async function toggleHookBridge(
  ctx: BridgeContext,
  name: string,
  scope: HookScope,
  enabled: boolean
): Promise<MessageHookItem[] | null> {
  const raw = await invokeBridge<{ hooks?: MessageHookItem[] }>("hooks_toggle", {
    ctx,
    name,
    scope,
    enabled,
  });
  return Array.isArray(raw?.hooks) ? raw.hooks : null;
}

export async function saveCommsAdminSettings(
  ctx: BridgeContext,
  patch: CommsAdminSettingsPatch
): Promise<SettingsSnapshot | null> {
  return invokeBridge<SettingsSnapshot>("save_comms_admin_settings", { ctx, patch });
}

export async function telegramMeshStepDown(ctx: BridgeContext): Promise<boolean> {
  const raw = await invokeBridge<Record<string, unknown>>("telegram_mesh_step_down", { ctx });
  return Boolean(raw && !raw.error);
}

export async function manageProfile(
  ctx: BridgeContext,
  action: "add" | "delete" | "use",
  name: string
): Promise<{ ok: boolean; settings?: SettingsSnapshot }> {
  const raw = await invokeBridge<{ ok?: boolean; settings?: SettingsSnapshot }>("profile_manage", {
    ctx,
    action,
    name,
  });
  return { ok: Boolean(raw?.ok), settings: raw?.settings };
}

export async function manageTeam(
  ctx: BridgeContext,
  action: "get" | "add_member" | "remove_member" | "set_remote",
  opts?: { name?: string; admin?: boolean; remote?: string }
): Promise<{ ok: boolean; settings?: SettingsSnapshot }> {
  const raw = await invokeBridge<{ ok?: boolean; settings?: SettingsSnapshot }>("team_manage", {
    ctx,
    action,
    name: opts?.name ?? null,
    admin: opts?.admin ?? false,
    remote: opts?.remote ?? null,
  });
  return { ok: Boolean(raw?.ok), settings: raw?.settings };
}

export interface DaemonNgrokStatus {
  installed?: boolean;
  binary?: string | null;
  running?: boolean;
  public_url?: string | null;
  last_error?: string | null;
}

export interface DaemonPairInfo {
  ok?: boolean;
  name: string;
  lan_ip?: string;
  lan_url: string;
  local_url?: string;
  public_url?: string | null;
  preferred_url?: string;
  port: number;
  token: string;
  bind_lan?: boolean;
  pair_uri: string;
  ngrok?: DaemonNgrokStatus;
  connected_mobiles?: number;
}

export async function daemonPairInfo(dataDir?: string): Promise<DaemonPairInfo | null> {
  return invokeBridge<DaemonPairInfo>("daemon_pair_info", { dataDir: dataDir ?? null });
}

export async function daemonNgrokOp(
  op: "ngrok_status" | "ngrok_install" | "ngrok_start" | "ngrok_stop",
  opts?: { dataDir?: string; authtoken?: string }
): Promise<DaemonNgrokStatus | null> {
  return invokeBridge<DaemonNgrokStatus>("daemon_ngrok_op", {
    dataDir: opts?.dataDir ?? null,
    op,
    authtoken: opts?.authtoken ?? null,
  });
}

export async function setWindowFullscreen(fullscreen: boolean): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke("set_window_fullscreen", { fullscreen });
  } catch {
    // ignore in non-desktop environments
  }
}

export interface ChatEditCard {
  index: number;
  role: string;
  summary: string;
  seqs: number[];
}

export interface OrchestraRoom {
  id: string;
  topic?: string;
  members?: string[];
}

export interface RoomMessage {
  from?: string;
  text: string;
  at_ms?: number;
}

export async function chatDumpZip(
  ctx: BridgeContext,
  sessionId: string
): Promise<{ ok: boolean; path?: string }> {
  const raw = await invokeBridge<{ ok?: boolean; path?: string }>("chat_dump_zip", { ctx, sessionId });
  return { ok: Boolean(raw?.ok), path: raw?.path };
}

export async function pickChatZip(): Promise<string | null> {
  return invokeBridge<string | null>("pick_chat_zip", {});
}

export async function chatLoadZip(
  ctx: BridgeContext,
  zipPath: string
): Promise<{ ok: boolean; session_id?: string; title?: string }> {
  const raw = await invokeBridge<{ ok?: boolean; session_id?: string; title?: string }>("chat_load_zip", {
    ctx,
    zipPath,
  });
  return { ok: Boolean(raw?.ok), session_id: raw?.session_id, title: raw?.title };
}

export async function fetchChatEditCards(
  ctx: BridgeContext,
  sessionId: string
): Promise<ChatEditCard[]> {
  const raw = await invokeBridge<{ cards?: ChatEditCard[] }>("chat_edit_cards", { ctx, sessionId });
  return Array.isArray(raw?.cards) ? raw.cards : [];
}

export async function saveChatEdit(
  ctx: BridgeContext,
  sessionId: string,
  name: string,
  deletedIndices: number[],
  textEdits?: Record<number, string>
): Promise<{ ok: boolean; session_id?: string; title?: string }> {
  const raw = await invokeBridge<{ ok?: boolean; session_id?: string; title?: string }>("chat_edit_save", {
    ctx,
    sessionId,
    name,
    deletedIndices,
    textEdits: textEdits && Object.keys(textEdits).length > 0 ? textEdits : undefined,
  });
  return { ok: Boolean(raw?.ok), session_id: raw?.session_id, title: raw?.title };
}

export async function leaveSession(
  ctx: BridgeContext,
  tabId: number,
  mode: string,
  remember: boolean
): Promise<boolean> {
  const raw = await invokeBridge<{ ok?: boolean }>("session_leave", { ctx, tabId, mode, remember });
  return Boolean(raw?.ok);
}

export async function fetchRoomsList(ctx: BridgeContext): Promise<OrchestraRoom[]> {
  const raw = await invokeBridge<{ rooms?: OrchestraRoom[] }>("rooms_list", { ctx });
  return Array.isArray(raw?.rooms) ? raw.rooms : [];
}

export async function readRoom(ctx: BridgeContext, roomId: string): Promise<RoomMessage[]> {
  const raw = await invokeBridge<{ messages?: RoomMessage[] }>("room_read", { ctx, roomId });
  return Array.isArray(raw?.messages) ? raw.messages : [];
}

export async function postRoomMessage(ctx: BridgeContext, roomId: string, text: string): Promise<boolean> {
  const raw = await invokeBridge<Record<string, unknown>>("room_post", { ctx, roomId, text });
  return Boolean(raw && !raw.error);
}

export async function closeRoom(ctx: BridgeContext, roomId: string, summary: string): Promise<boolean> {
  const raw = await invokeBridge<Record<string, unknown>>("room_close", { ctx, roomId, summary });
  return Boolean(raw && !raw.error);
}

export interface ProviderAuthItem {
  provider: string;
  label: string;
  signed_in: boolean;
  method: string;
}

export interface DashboardTunnelState {
  open?: boolean;
  url?: string | null;
  kind?: string | null;
  error?: string | null;
}

export async function fetchProviderAuthStatus(ctx: BridgeContext): Promise<ProviderAuthItem[]> {
  const raw = await invokeBridge<{ providers?: ProviderAuthItem[] }>("provider_auth_status", { ctx });
  return Array.isArray(raw?.providers) ? raw.providers : [];
}

export async function providerOauthLogin(
  ctx: BridgeContext,
  provider: string,
  profile?: string
): Promise<{ ok: boolean; command?: string; providers?: ProviderAuthItem[] }> {
  const raw = await invokeBridge<{
    ok?: boolean;
    command?: string;
    auth?: { providers?: ProviderAuthItem[] };
  }>("provider_oauth_login", { ctx, provider, profile: profile ?? null });
  return { ok: Boolean(raw?.ok), command: raw?.command, providers: raw?.auth?.providers };
}

export async function providerOauthLogout(
  ctx: BridgeContext,
  provider: string
): Promise<{ ok: boolean; providers?: ProviderAuthItem[] }> {
  const raw = await invokeBridge<{ ok?: boolean; auth?: { providers?: ProviderAuthItem[] } }>(
    "provider_oauth_logout",
    { ctx, provider }
  );
  return { ok: Boolean(raw?.ok), providers: raw?.auth?.providers };
}

export async function dashboardTunnelAction(
  ctx: BridgeContext,
  action: "status" | "open" | "close"
): Promise<DashboardTunnelState> {
  const raw = await invokeBridge<Record<string, unknown>>("dashboard_tunnel_action", { ctx, action });
  if (!raw) return { open: false };
  const url =
    (typeof raw.url === "string" && raw.url) ||
    (typeof raw.public_url === "string" && raw.public_url) ||
    null;
  return {
    open: Boolean(raw.open ?? raw.running ?? url),
    url,
    kind: typeof raw.kind === "string" ? raw.kind : null,
    error: typeof raw.error === "string" ? raw.error : null,
  };
}

export interface VoiceStatusResult {
  ok: boolean;
  provider?: string;
  model?: string;
  whisper_available?: boolean;
  ffmpeg_available?: boolean;
  summary?: string;
}

export async function testVoiceStatus(ctx: BridgeContext): Promise<VoiceStatusResult> {
  const raw = await invokeBridge<VoiceStatusResult>("voice_status_and_test", { ctx });
  return raw ?? { ok: false, summary: "Voice status unavailable" };
}

export async function transcribeVoiceAudio(
  ctx: BridgeContext,
  audioBase64: string,
  mimeType: string
): Promise<{ ok: boolean; text?: string; error?: string }> {
  const raw = await invokeBridge<{ ok?: boolean; text?: string; error?: string }>(
    "voice_transcribe_audio",
    { ctx, audioBase64, mimeType }
  );
  return { ok: Boolean(raw?.ok), text: raw?.text, error: raw?.error };
}

export async function downloadVoiceModel(
  ctx: BridgeContext,
  model: string
): Promise<{ ok: boolean; message?: string }> {
  const raw = await invokeBridge<{ ok?: boolean; message?: string }>("voice_download_model", {
    ctx,
    model,
  });
  return { ok: Boolean(raw?.ok), message: raw?.message };
}

export interface RouterRuleItem {
  pattern: string;
  provider: string;
  model: string;
}

export async function fetchRouterRules(ctx: BridgeContext): Promise<RouterRuleItem[]> {
  const raw = await invokeBridge<{ rules?: RouterRuleItem[] }>("router_rules", { ctx });
  return Array.isArray(raw?.rules) ? raw.rules : [];
}

export async function saveRouterRules(
  ctx: BridgeContext,
  rules: RouterRuleItem[]
): Promise<RouterRuleItem[] | null> {
  const raw = await invokeBridge<{ ok?: boolean; rules?: RouterRuleItem[] }>("save_router_rules", {
    ctx,
    rules,
  });
  return Array.isArray(raw?.rules) ? raw.rules : null;
}

export async function migrateJournalStorage(
  ctx: BridgeContext,
  params: { adapter: string; url: string; database: string; user: string; password: string }
): Promise<{ ok: boolean; error?: string }> {
  const raw = await invokeBridge<{ ok?: boolean; error?: string }>("journal_migrate", {
    ctx,
    ...params,
  });
  return { ok: Boolean(raw?.ok), error: raw?.error };
}

export async function deleteChatSession(
  ctx: BridgeContext,
  sessionId: string
): Promise<boolean> {
  const raw = await invokeBridge<{ ok?: boolean }>("chat_delete_session", { ctx, sessionId });
  return Boolean(raw?.ok);
}

export interface OrchestraSubagent {
  nick: string;
  session_id: string;
  adapter?: string;
  model?: string;
  task?: number | null;
  busy?: boolean;
  pending_permission?: { tool?: string; summary?: string } | null;
}

export async function fetchOrchestraState(
  ctx: BridgeContext
): Promise<{ orchestrating: boolean; subagents: OrchestraSubagent[] }> {
  const raw = await invokeBridge<{ orchestrating?: boolean; subagents?: OrchestraSubagent[] }>(
    "orchestra_subagents",
    { ctx }
  );
  return {
    orchestrating: Boolean(raw?.orchestrating),
    subagents: Array.isArray(raw?.subagents) ? raw.subagents : [],
  };
}

export async function fetchOrchestraSubagents(ctx: BridgeContext): Promise<OrchestraSubagent[]> {
  const res = await fetchOrchestraState(ctx);
  return res.subagents;
}

export async function answerOrchestraPermission(
  ctx: BridgeContext,
  nick: string,
  answer: "once" | "always" | "deny"
): Promise<boolean> {
  const raw = await invokeBridge<Record<string, unknown>>("orchestra_answer_permission", {
    ctx,
    nick,
    answer,
  });
  return Boolean(raw && !raw.error);
}

export async function orchestraToggle(
  ctx: BridgeContext,
  tabId: number,
  on: boolean
): Promise<{ ok: boolean; text?: string }> {
  const raw = await invokeBridge<Record<string, unknown>>("orchestra_toggle", { ctx, tabId, on });
  return { ok: Boolean(raw && !raw.error), text: typeof raw?.text === "string" ? raw.text : undefined };
}

export async function orchestraSpawnSlave(
  ctx: BridgeContext,
  tabId: number,
  params: { nick: string; adapter: string; model: string; task: number }
): Promise<{ ok: boolean; error?: string; nick?: string }> {
  const raw = await invokeBridge<Record<string, unknown>>("orchestra_spawn_slave", {
    ctx,
    tabId,
    nick: params.nick,
    adapter: params.adapter,
    model: params.model,
    task: params.task,
  });
  return {
    ok: Boolean(raw && !raw.error),
    error: typeof raw?.error === "string" ? raw.error : undefined,
    nick: typeof raw?.nick === "string" ? raw.nick : params.nick,
  };
}

export async function orchestraReadSlave(
  ctx: BridgeContext,
  tabId: number,
  nick: string
): Promise<string> {
  const raw = await invokeBridge<Record<string, unknown>>("orchestra_read_slave", { ctx, tabId, nick });
  if (typeof raw?.log === "string") return raw.log;
  if (raw && !raw.error) return JSON.stringify(raw, null, 2);
  return "No log output yet.";
}

export async function orchestraCloseSlave(
  ctx: BridgeContext,
  tabId: number,
  nick: string
): Promise<boolean> {
  const raw = await invokeBridge<Record<string, unknown>>("orchestra_close_slave", { ctx, tabId, nick });
  return Boolean(raw && !raw.error);
}

export async function spawnSlaveWindow(params: {
  nick: string;
  sessionId?: string;
  projectRoot: string;
  adapter?: string;
  model?: string;
  taskId?: number | null;
}): Promise<boolean> {
  const raw = await invokeBridge<{ ok?: boolean }>("spawn_slave_window", {
    nick: params.nick,
    sessionId: params.sessionId ?? null,
    projectRoot: params.projectRoot,
    adapter: params.adapter ?? null,
    model: params.model ?? null,
    taskId: params.taskId ?? null,
  });
  return Boolean(raw?.ok);
}

export async function closeSlaveWindow(nick: string): Promise<boolean> {
  const raw = await invokeBridge<{ ok?: boolean }>("close_slave_window", { nick });
  return Boolean(raw?.ok);
}

export interface PromptBlock {
  id: string;
  category: string;
  tier: string | null;
  key: string;
  title: string;
  path: string;
  editable: boolean;
  resettable: boolean;
  overridden: boolean;
  bytes: number;
  est_tokens: number;
  content: string;
}

export async function promptsList(ctx: BridgeContext): Promise<{ prompts_dir: string; items: PromptBlock[] }> {
  if (!isTauriRuntime()) return { prompts_dir: "", items: [] };
  const raw = await invoke<Record<string, unknown>>("prompts_list", { ctx });
  return {
    prompts_dir: String(raw?.prompts_dir ?? ""),
    items: Array.isArray(raw?.items) ? (raw.items as PromptBlock[]) : [],
  };
}

export async function promptSave(
  ctx: BridgeContext,
  input: { tier?: string; key?: string; path?: string; content: string }
): Promise<Record<string, unknown>> {
  if (!isTauriRuntime()) return { ok: false };
  return invoke<Record<string, unknown>>("prompt_save", { ctx, input });
}

export async function promptReset(
  ctx: BridgeContext,
  input: { tier: string; key: string }
): Promise<Record<string, unknown>> {
  if (!isTauriRuntime()) return { ok: false };
  return invoke<Record<string, unknown>>("prompt_reset", { ctx, input });
}

export async function saveSettingsDefaults(
  ctx: BridgeContext,
  patch: SettingsDefaultsPatch
): Promise<SettingsSnapshot | null> {
  return invokeBridge<SettingsSnapshot>("save_settings_defaults", { ctx, patch });
}

export async function computerStop(dataDir: string): Promise<boolean> {
  const res = await invokeBridge<{ ok?: boolean; stopped?: boolean }>("computer_stop", { dataDir });
  return Boolean(res?.ok || res?.stopped);
}

export async function computerResume(dataDir: string): Promise<boolean> {
  const res = await invokeBridge<{ ok?: boolean; stopped?: boolean }>("computer_resume", { dataDir });
  return Boolean(res?.ok || res?.stopped === false);
}

export async function fetchProjectDashboardUrl(ctx: BridgeContext): Promise<string | null> {
  const raw = await invokeBridge<{ connected?: boolean; url?: string | null }>("project_dashboard_url", { ctx });
  return typeof raw?.url === "string" && raw.url.length > 0 ? raw.url : null;
}

export interface MapPreviewNode {
  id: number;
  parent?: number | null;
  kind: string;
  text: string;
  state: string;
  refs?: number[];
}

export interface MapPreviewEdge {
  from: number;
  to: number;
  label?: string;
}

export interface MapPreviewData {
  connected: boolean;
  found: boolean;
  id: number;
  kind: "flowchart" | "mindmap";
  title: string;
  direction?: string;
  root?: number;
  nodes: MapPreviewNode[];
  edges: MapPreviewEdge[];
}

export interface ActivePlanNode {
  id: number;
  kind: string;
  text: string;
  state: string;
  active?: boolean;
  refs?: number[];
}

export interface ActivePlanData {
  connected: boolean;
  active: boolean;
  map_id?: number;
  title?: string;
  state?: string;
  step_index?: number;
  step_total?: number;
  active_node_id?: number | null;
  nodes: ActivePlanNode[];
  edges: MapPreviewEdge[];
}

export async function fetchProjectActivePlan(
  ctx: BridgeContext,
  sessionId?: string
): Promise<ActivePlanData | null> {
  const raw = await invokeBridge<ActivePlanData>("project_active_plan", {
    ctx,
    sessionId: sessionId ?? null,
  });
  if (!raw || !raw.active || !raw.map_id) return null;
  return {
    connected: Boolean(raw.connected),
    active: true,
    map_id: Number(raw.map_id),
    title: raw.title ? String(raw.title) : `Flowchart #${raw.map_id}`,
    state: raw.state ? String(raw.state) : "running",
    step_index: typeof raw.step_index === "number" ? raw.step_index : 1,
    step_total: typeof raw.step_total === "number" ? raw.step_total : 1,
    active_node_id: typeof raw.active_node_id === "number" ? raw.active_node_id : null,
    nodes: Array.isArray(raw.nodes) ? raw.nodes : [],
    edges: Array.isArray(raw.edges) ? raw.edges : [],
  };
}

export type GraphSearchScope = "all" | "graph" | "journal" | "mindmaps" | "flowcharts" | "chats" | "settings";

export interface GraphSearchLinkedRef {
  id: number;
  title: string;
  via: string;
}

export interface GraphSearchJournalHit {
  id: number;
  category: string;
  title: string;
  snippet: string;
  body: string;
  flags: string[];
  tags: string[];
  open: boolean;
  created: string;
  links_count: number;
  linked: GraphSearchLinkedRef[];
}

export interface GraphSearchMapNode {
  id: number;
  kind: string;
  text: string;
  state: "open" | "done" | "dropped";
  parent?: number | null;
  refs: number[];
}

export interface GraphSearchMapEdge {
  from: number;
  to: number;
  label?: string;
}

export interface GraphSearchMapHit {
  id: number;
  kind: "mindmap" | "flowchart";
  title: string;
  direction?: string;
  closed: boolean;
  root: number;
  nodes_count: number;
  matched_node_id?: number | null;
  matched_snippet?: string;
  refs: number[];
  nodes: GraphSearchMapNode[];
  edges: GraphSearchMapEdge[];
}

export interface GraphSearchNodeHit {
  id: number;
  map_id: number | null;
  map_kind: "mindmap" | "flowchart" | "journal";
  map_title: string;
  kind: string;
  state: string;
  text: string;
  refs: number[];
}

export interface GraphSearchResult {
  connected: boolean;
  elapsed_ms: number;
  query: string;
  scope: string;
  counts: {
    graph: number;
    journal: number;
    mindmaps: number;
    flowcharts: number;
  };
  journal: GraphSearchJournalHit[];
  mindmaps: GraphSearchMapHit[];
  flowcharts: GraphSearchMapHit[];
  graph_nodes: GraphSearchNodeHit[];
}

export async function searchProjectGraph(
  ctx: BridgeContext,
  query: string,
  scope: GraphSearchScope = "all",
  limit = 20
): Promise<GraphSearchResult> {
  const raw = await invokeBridge<Partial<GraphSearchResult>>("project_graph_search", {
    ctx,
    query,
    scope,
    limit,
  });
  if (!raw || raw.connected !== true) {
    return {
      connected: false,
      elapsed_ms: Number(raw?.elapsed_ms ?? 0),
      query,
      scope,
      counts: { graph: 0, journal: 0, mindmaps: 0, flowcharts: 0 },
      journal: [],
      mindmaps: [],
      flowcharts: [],
      graph_nodes: [],
    };
  }
  return {
    connected: true,
    elapsed_ms: Number(raw.elapsed_ms ?? 0),
    query: String(raw.query ?? query),
    scope: String(raw.scope ?? scope),
    counts: {
      graph: Number(raw.counts?.graph ?? 0),
      journal: Number(raw.counts?.journal ?? 0),
      mindmaps: Number(raw.counts?.mindmaps ?? 0),
      flowcharts: Number(raw.counts?.flowcharts ?? 0),
    },
    journal: Array.isArray(raw.journal) ? raw.journal : [],
    mindmaps: Array.isArray(raw.mindmaps) ? raw.mindmaps : [],
    flowcharts: Array.isArray(raw.flowcharts) ? raw.flowcharts : [],
    graph_nodes: Array.isArray(raw.graph_nodes) ? raw.graph_nodes : [],
  };
}

export async function fetchProjectMapPreview(
  ctx: BridgeContext,
  mapId: number
): Promise<MapPreviewData | null> {
  const raw = await invokeBridge<MapPreviewData>("project_map_preview", { ctx, mapId });
  if (!raw || !raw.found) return null;
  return {
    connected: Boolean(raw.connected),
    found: Boolean(raw.found),
    id: Number(raw.id ?? mapId),
    kind: raw.kind === "mindmap" ? "mindmap" : "flowchart",
    title: String(raw.title ?? `Map #${mapId}`),
    direction: raw.direction ? String(raw.direction) : "right",
    root: typeof raw.root === "number" ? raw.root : undefined,
    nodes: Array.isArray(raw.nodes) ? raw.nodes : [],
    edges: Array.isArray(raw.edges) ? raw.edges : [],
  };
}

export async function inspectAttachments(paths: string[]): Promise<AttachmentItem[]> {
  if (!paths || paths.length === 0) return [];
  const raw = await invokeBridge<Array<{
    path?: string;
    name?: string;
    size_bytes?: number;
    is_image?: boolean;
    mime?: string;
    preview_url?: string | null;
  }>>("inspect_attachments", { paths });
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((a) => typeof a?.path === "string" && a.path.length > 0)
    .map((a) => ({
      path: String(a.path),
      name: String(a.name ?? a.path),
      size_bytes: typeof a.size_bytes === "number" ? a.size_bytes : undefined,
      is_image: Boolean(a.is_image),
      mime: a.mime ? String(a.mime) : undefined,
      previewUrl: typeof a.preview_url === "string" ? a.preview_url : undefined,
    }));
}

export async function subscribeNativeDragDrop(handlers: {
  onEnter?: () => void;
  onLeave?: () => void;
  onDrop: (paths: string[]) => void;
}): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  try {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    const unlisten = await getCurrentWebview().onDragDropEvent((event) => {
      const payload = event.payload;
      if (payload.type === "enter" || payload.type === "over") {
        handlers.onEnter?.();
      } else if (payload.type === "leave") {
        handlers.onLeave?.();
      } else if (payload.type === "drop") {
        handlers.onLeave?.();
        if (Array.isArray(payload.paths) && payload.paths.length > 0) {
          handlers.onDrop(payload.paths);
        }
      }
    });
    return unlisten;
  } catch {
    return () => {};
  }
}

export async function pickAttachments(): Promise<AttachmentItem[]> {
  const raw = await invokeBridge<Array<{
    path?: string;
    name?: string;
    size_bytes?: number;
    is_image?: boolean;
    mime?: string;
    preview_url?: string | null;
  }>>("pick_attachments");
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((a) => typeof a?.path === "string" && a.path.length > 0)
    .map((a) => ({
      path: String(a.path),
      name: String(a.name ?? a.path),
      size_bytes: typeof a.size_bytes === "number" ? a.size_bytes : undefined,
      is_image: Boolean(a.is_image),
      mime: a.mime ? String(a.mime) : undefined,
      previewUrl: typeof a.preview_url === "string" ? a.preview_url : undefined,
    }));
}

export async function saveClipboardImage(
  dataDir: string,
  base64Data: string,
  ext = "png"
): Promise<AttachmentItem | null> {
  const raw = await invokeBridge<{
    path?: string;
    name?: string;
    size_bytes?: number;
    is_image?: boolean;
    mime?: string;
    preview_url?: string | null;
  }>("save_clipboard_image", { dataDir, base64Data, ext });
  if (!raw?.path) return null;
  return {
    path: String(raw.path),
    name: String(raw.name ?? raw.path),
    size_bytes: typeof raw.size_bytes === "number" ? raw.size_bytes : undefined,
    is_image: Boolean(raw.is_image),
    mime: raw.mime ? String(raw.mime) : undefined,
    previewUrl: typeof raw.preview_url === "string" ? raw.preview_url : undefined,
  };
}

export interface JournalEntryDetail {
  id: number;
  category: string;
  body: string;
  title: string;
  tags: string[];
  flags: string[];
  open: boolean;
  created?: string;
}

function normalizeJournalEntry(raw: Record<string, unknown>): JournalEntryDetail {
  const body = String(raw.body ?? raw.title ?? "");
  const firstLine = body.split("\n")[0]?.trim() || `#${raw.id}`;
  const rawFlags = Array.isArray(raw.flags) ? raw.flags : [];
  const flags = rawFlags
    .map((f) => (typeof f === "string" ? f : typeof f === "object" && f && "flag" in f ? String((f as Record<string, unknown>).flag) : ""))
    .filter(Boolean);
  const open =
    typeof raw.open === "boolean"
      ? raw.open
      : rawFlags.some((f) => typeof f === "object" && f !== null && (f as Record<string, unknown>).open === true);
  return {
    id: Number(raw.id ?? 0),
    category: String(raw.category ?? "todo"),
    body,
    title: firstLine.length > 96 ? `${firstLine.slice(0, 95)}…` : firstLine,
    tags: Array.isArray(raw.tags) ? raw.tags.map(String) : [],
    flags,
    open,
    created: raw.created ? String(raw.created) : undefined,
  };
}

export async function browseJournal(
  ctx: BridgeContext,
  opts: { query?: string; flag?: string; open?: boolean; limit?: number } = {}
): Promise<{ connected: boolean; total: number; entries: JournalEntryDetail[] }> {
  const raw = await invokeBridge<{
    connected?: boolean;
    total?: number;
    entries?: Array<Record<string, unknown>>;
  }>("journal_browse", {
    ctx,
    query: opts.query ?? null,
    flag: opts.flag ?? null,
    open: typeof opts.open === "boolean" ? opts.open : null,
    limit: opts.limit ?? 60,
  });
  if (!raw || raw.connected === false) {
    return { connected: false, total: 0, entries: [] };
  }
  const entries = Array.isArray(raw.entries) ? raw.entries.map(normalizeJournalEntry) : [];
  return {
    connected: true,
    total: typeof raw.total === "number" ? raw.total : entries.length,
    entries,
  };
}

export async function getJournalEntry(
  ctx: BridgeContext,
  id: number
): Promise<JournalEntryDetail | null> {
  const raw = await invokeBridge<Record<string, unknown> | null>("journal_get_entry", { ctx, id });
  if (!raw || typeof raw !== "object" || !raw.id) return null;
  return normalizeJournalEntry(raw);
}

export async function editJournalEntry(
  ctx: BridgeContext,
  id: number,
  body: string,
  tags?: string[]
): Promise<JournalEntryDetail | null> {
  const raw = await invokeBridge<Record<string, unknown> | null>("journal_edit_entry", {
    ctx,
    id,
    body,
    tags: tags ?? null,
  });
  if (!raw || typeof raw !== "object" || !raw.id) return null;
  return normalizeJournalEntry(raw);
}

export async function deleteJournalEntry(ctx: BridgeContext, id: number): Promise<boolean> {
  const raw = await invokeBridge<{ deleted?: boolean }>("journal_delete_entry", { ctx, id });
  return Boolean(raw?.deleted);
}

export async function addJournalTodo(
  ctx: BridgeContext,
  body: string,
  tags: string[]
): Promise<JournalEntryDetail | null> {
  const raw = await invokeBridge<Record<string, unknown> | null>("journal_add_todo", {
    ctx,
    body,
    tags,
  });
  if (!raw || typeof raw !== "object" || !raw.id) return null;
  return normalizeJournalEntry(raw);
}

export interface RelaunchState {
  project_root?: string | null;
  session_id?: string | null;
  active_tab?: string | null;
  theme?: string | null;
  callback_url?: string | null;
  created_at_ms: number;
}

export async function takeRelaunchState(dataDir: string): Promise<RelaunchState | null> {
  if (!dataDir) return null;
  const raw = await invokeBridge<RelaunchState | null>("take_relaunch_state", { dataDir });
  if (!raw || typeof raw !== "object" || !raw.created_at_ms) return null;
  return raw;
}

export async function notifyRelaunchCallback(
  callbackUrl: string,
  label: string,
  text: string
): Promise<boolean> {
  if (!callbackUrl) return false;
  const raw = await invokeBridge<{ ok?: boolean }>("notify_relaunch_callback", {
    callbackUrl,
    label,
    text,
  });
  return Boolean(raw?.ok);
}

export interface SkillItem {
  name: string;
  scope: "project" | "user" | string;
  description: string;
  path: string;
}

export async function stopMonitor(dataDir: string, id: string): Promise<boolean> {
  if (!dataDir || !id.trim()) return false;
  const raw = await invokeBridge<Record<string, unknown> | null>("monitor_stop", { dataDir, id });
  return Boolean(raw && !raw.error);
}

export async function fetchSkillsList(ctx: BridgeContext): Promise<SkillItem[]> {
  const raw = await invokeBridge<{ skills?: SkillItem[] }>("skills_list", { ctx });
  return Array.isArray(raw?.skills) ? raw.skills : [];
}

export async function initProjectScaffold(
  ctx: BridgeContext
): Promise<{ ok: boolean; created: string[]; error?: string }> {
  const raw = await invokeBridge<{ ok?: boolean; created?: string[]; error?: string }>("project_init", { ctx });
  return {
    ok: Boolean(raw?.ok),
    created: Array.isArray(raw?.created) ? raw.created : [],
    error: raw?.error,
  };
}

export async function sendSessionControl(
  ctx: BridgeContext,
  tabId: number,
  op: string,
  payload: Record<string, unknown> = {}
): Promise<Record<string, unknown> | null> {
  return invokeBridge<Record<string, unknown>>("session_control_op", {
    ctx,
    tabId,
    op,
    payload,
  });
}

let nextLocalTabId = 1;

export function createEmptyChat(projectRoot?: string, adapter: AdapterKind = "Antigravity", model?: string): ChatSession {
  const tabId = nextLocalTabId++;
  return {
    id: `chat-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    tabId,
    title: "New Chat",
    projectRoot,
    adapter,
    model: model || ADAPTER_MODELS[adapter],
    mode: "chat",
    messages: [],
  };
}
