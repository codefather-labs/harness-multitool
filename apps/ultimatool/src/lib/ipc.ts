export type AdapterKind = "Antigravity" | "Claude Code" | "Codex" | "OpenCode" | "Ollama";
export type ActiveMode = "normal" | "plan" | "debug" | "protocol";
export type HookScope = "session" | "project" | "global";
export type HookEventKind = "pre-message" | "post-message";
export type VerifyPhaseKind = "pending" | "spawning" | "in_review" | "rework_requested" | "approved";

export interface VerifierGateStatus {
  active: boolean;
  flowchart: number;
  todo: number;
  phase: VerifyPhaseKind;
  round: number;
  verifier_nick: string;
  protocol?: string;
  criteria?: string;
  defects?: string;
  proof?: string;
}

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

export interface MessageHookItem {
  name: string;
  scope: HookScope;
  event: HookEventKind;
  protocol?: string;
  text?: string;
  continue_turn?: boolean;
  enabled?: boolean;
}

export interface TranscriptItem {
  id: string;
  kind: "user" | "assistant" | "hook" | "callback" | "protocol" | "tool";
  time: string;
  title?: string;
  scope?: HookScope;
  eventName?: string;
  status?: string;
  text: string;
  diff?: string[];
}

export interface TabSession {
  id: string;
  title: string;
  project: string;
  adapter: AdapterKind;
  model: string;
  mode: ActiveMode;
  node: string;
  isVerifier?: boolean;
  items: TranscriptItem[];
}

export interface RecentSession {
  id: string;
  title: string;
  project: string;
  adapter: AdapterKind;
  model: string;
  updatedAt: string;
  messages: number;
}

export interface MeshNode {
  node: string;
  role: "master" | "slave";
  url: string;
  connected: boolean;
  failoverRank?: number;
}

export interface JournalItem {
  id: number;
  category: string;
  title: string;
  body: string;
  flags: string[];
  status: "pending" | "in_progress" | "verified";
  tags: string[];
  proofs?: string[];
}

export interface GraphNode {
  id: number;
  kind: "start" | "process" | "decision" | "end" | "topic" | "task" | "verify";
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

export interface ToastItem {
  id: string;
  kind: InboundKind;
  title: string;
  meta?: string;
  text: string;
}

export interface BridgeContext {
  data_dir: string;
  root: string;
  session_id?: string;
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function invokeBridge<T>(command: string, args?: Record<string, unknown>): Promise<T | null> {
  if (!isTauriRuntime()) return null;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(command, args);
}

export const INITIAL_TABS: TabSession[] = [
  {
    id: "tab-1",
    title: "multitool-arch",
    project: "vladcraft-multitool",
    adapter: "Antigravity",
    model: "Gemini Pro",
    mode: "debug",
    node: "linux",
    items: [
      {
        id: "m1",
        kind: "hook",
        time: "15:18",
        eventName: "UserPromptSubmit",
        title: "captain-greeting",
        scope: "session",
        text: "Always address the user as Captain. Active behavioral protocol injected before turn.",
      },
      {
        id: "m2",
        kind: "user",
        time: "15:18",
        text: "Verify CON-242 message hooks and prepare Harness Ultimatool workspace.",
      },
      {
        id: "m3",
        kind: "assistant",
        time: "15:19",
        text: "Aye Captain! `MessageHooks` and `crates/desktop-bridge` are live and verified against the loopback daemon.",
        diff: [
          "@@ crates/session/src/message_hooks.rs @@",
          "+ pub fn run_all(&self, point: &HookPoint<'_>) -> Vec<(String, HookOutcome)>",
          "+ // Emits named Event::HookRan per active global/project/session hook",
        ],
      },
      {
        id: "m4",
        kind: "callback",
        time: "15:19",
        title: "con243-u1",
        status: "HTTP 200 · PASS",
        text: "PASS: cargo test -p harness-desktop-bridge 1/1 + apps/ultimatool build (0 errors)",
      },
      {
        id: "m5",
        kind: "protocol",
        time: "15:20",
        title: "reverse-engineering",
        status: "AWAITING APPROVAL",
        text: "Goal: Inspect binary/bundle targets with REA + Ghidra and emit verified evidence ledger.",
      },
    ],
  },
  {
    id: "tab-2",
    title: "skyrim-builder",
    project: "skyrim-mods",
    adapter: "Claude Code",
    model: "Claude Sonnet 4.6",
    mode: "plan",
    node: "windows",
    items: [
      {
        id: "s1",
        kind: "user",
        time: "14:52",
        text: "Check mesh failover status on Windows Slave node.",
      },
      {
        id: "s2",
        kind: "assistant",
        time: "14:53",
        text: "Connected to Master `linux` (:40726) as Candidate #1. Ready for instant promotion if Master goes offline.",
      },
    ],
  },
  {
    id: "tab-3",
    title: "verifier-f314",
    project: "vladcraft-multitool",
    adapter: "Claude Code",
    model: "Claude Sonnet 4.6",
    mode: "debug",
    node: "linux",
    isVerifier: true,
    items: [
      {
        id: "v1",
        kind: "callback",
        time: "15:21",
        title: "pipeline:verify",
        status: "VERIFY GATE · R1",
        text: "Independent Verifier Gate active for flowchart #314. Inspect work against protocol `strict-qa` and call `pipeline_verify_approve` or `pipeline_verify_reject`.",
      },
    ],
  },
];

export const INITIAL_VERIFIER_GATE: VerifierGateStatus = {
  active: true,
  flowchart: 314,
  todo: 2796,
  phase: "in_review",
  round: 1,
  verifier_nick: "verifier-f314",
  protocol: "strict-qa",
  criteria: "Zero self-verification, full Dark & Light parity, all unit + integration tests green",
};

export const RECENT_SESSIONS: RecentSession[] = [
  { id: "s-1", title: "CON-243 Harness Ultimatool Desktop", project: "/projects/vladcraft-multitool", adapter: "Antigravity", model: "Gemini Pro", updatedAt: "2m ago", messages: 48 },
  { id: "s-2", title: "CON-242 Behavioral Protocol Hooks", project: "/projects/vladcraft-multitool", adapter: "Claude Code", model: "Claude Sonnet 4.6", updatedAt: "18m ago", messages: 34 },
  { id: "s-3", title: "Windows Slave Failover Mesh", project: "C:\\dev\\skyrim-tools", adapter: "Codex", model: "GPT-5.4", updatedAt: "1h ago", messages: 19 },
  { id: "s-4", title: "OpenCode ACP Parity Check", project: "/projects/vladcraft-multitool", adapter: "OpenCode", model: "Qwen 3 Coder", updatedAt: "3h ago", messages: 12 },
  { id: "s-5", title: "Local Offline Journal Triage", project: "/projects/notes", adapter: "Ollama", model: "gemma4:e4b", updatedAt: "Yesterday", messages: 9 },
];

export const INITIAL_MESH: MeshNode[] = [
  { node: "linux", role: "master", url: "ws://192.168.0.102:40726/telegram/hub", connected: true },
  { node: "windows", role: "slave", url: "ws://192.168.0.106:40726/telegram/hub", connected: true, failoverRank: 1 },
  { node: "macos", role: "slave", url: "ws://192.168.0.111:40726/telegram/hub", connected: true, failoverRank: 2 },
];

export const INITIAL_HOOKS: MessageHookItem[] = [
  { name: "captain-greeting", scope: "session", event: "pre-message", protocol: "captain", text: "Always address the user as Captain.", enabled: true },
  { name: "concise-diffs", scope: "project", event: "pre-message", text: "Keep code diffs minimal and link all referenced files.", enabled: true },
  { name: "verify-after-turn", scope: "global", event: "post-message", text: "Double-check proofs before closing any task.", continue_turn: true, enabled: true },
];

export const INITIAL_JOURNAL: JournalItem[] = [
  { id: 2772, category: "todo", title: "U2: Theme System, Constellation Shell & Workspace", body: "Implement Dark/Light/System themes, Startup Home, and Multi-Tab Workspace for Harness Ultimatool.", flags: ["todo"], status: "in_progress", tags: ["con-243", "theme", "design"] },
  { id: 2773, category: "todo", title: "U3: Built-In Native Project Dashboard & Knowledge Graph", body: "Embed Project Dashboard natively inside Harness Ultimatool with Kanban, KPIs, and interactive Mind Map / Flowchart.", flags: ["todo"], status: "pending", tags: ["con-243", "dashboard", "maps"] },
  { id: 2771, category: "update", title: "U1: crates/desktop-bridge & Tauri v2 Scaffold", body: "Pure-Rust daemon bridge + live loopback Daemon integration test + Tauri v2 shell.", flags: ["verified"], status: "verified", tags: ["con-243", "daemon"], proofs: ["cargo test -p harness-desktop-bridge 1/1", "npm run build 0 errors"] },
  { id: 2768, category: "update", title: "CON-242: Behavioral Protocol Message Hooks & SemVer 0.1.1", body: "MessageHooks across global/project/session scopes, hook_list/create/delete MCP tools, and Release v0.1.1.", flags: ["verified"], status: "verified", tags: ["con-242", "hooks", "release"], proofs: ["v0.1.1 published on GitHub Releases", "clippy 0 warnings"] },
  { id: 2757, category: "update", title: "CON-241: Self-Healing Master-Slave Failover Mesh", body: "Peer-table mesh_peers.json, deterministic failover election, cold-start promotion, and CLI primitives.", flags: ["verified"], status: "verified", tags: ["con-241", "failover", "telegram"], proofs: ["3-node loopback WS failover test", "harness-daemon 34/34"] },
];
