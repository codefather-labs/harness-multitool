import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

describe("Harness Ultimatool — Zero-Mock Classic LLM Desktop (CON-246)", () => {
  beforeEach(() => {
    localStorage.clear();
    invokeMock.mockReset();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  afterEach(() => {
    cleanup();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("opens directly into a clean classic LLM chat with zero hardcoded mocks", () => {
    const { container } = render(<App />);
    expect(screen.getByText(/What would you like to build\?/i)).toBeInTheDocument();
    expect(screen.getByLabelText(/message composer/i)).toBeInTheDocument();

    // Assert zero internal/mock strings leak anywhere in the DOM
    const text = container.textContent ?? "";
    for (const forbidden of ["vladcraft-multitool", "skyrim-builder", "multitool-arch", "verifier-f314", "captain-greeting"]) {
      expect(text).not.toContain(forbidden);
    }

    // Send a prompt in the clean chat
    const input = screen.getByLabelText(/message composer/i);
    fireEvent.change(input, { target: { value: "Hello Ultimatool" } });
    fireEvent.submit(input.closest("form")!);
    expect(screen.getAllByText("Hello Ultimatool").length).toBeGreaterThanOrEqual(1);

    // Model selector lives neatly under the composer input (never a native top-bar <select>),
    // and harness modes are controlled by the agent, never manual top-bar Chat/Plan/Debug toggles.
    expect(container.querySelector("select")).toBeNull();
    expect(screen.queryByRole("button", { name: /^Plan$/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Debug$/i })).toBeNull();
    const picker = screen.getByRole("button", { name: /select model/i });
    fireEvent.click(picker);
    fireEvent.click(screen.getByRole("option", { name: /claude-sonnet-4-5/i }));
    expect(picker.textContent).toContain("Claude Code · claude-sonnet-4-5");
  });

  it("opens a project explicitly via Open Project modal and switches Dark/Light themes", async () => {
    render(<App />);
    expect(document.documentElement.dataset.theme).toBe("dark");
    fireEvent.click(screen.getByRole("button", { name: /switch theme/i }));
    expect(document.documentElement.dataset.theme).toBe("light");

    // Open Project explicitly
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);
    const pathInput = screen.getByLabelText(/project folder path/i);
    fireEvent.change(pathInput, { target: { value: "/workspace/my-app" } });
    fireEvent.submit(pathInput.closest("form")!);

    expect(await screen.findByText(/Opened my-app/i)).toBeInTheDocument();
  });

  it("shows clean empty states on all 6 dashboard tabs and Settings when no project is open", () => {
    render(<App />);
    for (const label of ["Updates", "Journal", "Mind maps", "Flowcharts", "Games", "Agents"]) {
      fireEvent.click(screen.getByRole("button", { name: new RegExp(`^${label}$`, "i") }));
      expect(screen.getByRole("heading", { name: new RegExp(`^${label}$`, "i") })).toBeInTheDocument();
      expect(screen.getByText(/Open a project with a \.harness folder/i)).toBeInTheDocument();
    }

    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));
    // All 16 multitool Settings sections are present, with zero native <select> dropdowns
    for (const tab of ["Provider", "Tools", "Policy", "Memory", "Router", "Telegram", "Behaviour", "Pipelines"]) {
      expect(screen.getByRole("button", { name: new RegExp(`^${tab}$`, "i") })).toBeInTheDocument();
    }
    fireEvent.click(screen.getByRole("button", { name: /^Behaviour$/i }));
    expect(document.querySelector("select")).toBeNull();
    fireEvent.change(screen.getByLabelText(/new hook name/i), { target: { value: "lint-rule" } });
    fireEvent.change(screen.getByLabelText(/new hook instruction/i), { target: { value: "Run tests before reply." } });
    fireEvent.click(screen.getByRole("button", { name: /add hook/i }));
    expect(screen.getByText("lint-rule")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /delete hook lint-rule/i }));
    expect(screen.queryByText("lint-rule")).not.toBeInTheDocument();
  });

  it("loads real project sessions and conversation transcript when a .harness project is opened", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/workspace/sample-project",
            name: "sample-project",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: true,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 0, active_monitors: 0 } };
        case "graph_snapshot":
          return { connected: true, maps: [] };
        case "hooks_list":
          return { hooks: [] };
        case "project_dashboard_url":
          return { connected: true, project_id: "proj-1", url: "http://127.0.0.1:40725/dashboard/project/proj-1?token=abc" };
        case "project_sessions":
          return {
            sessions: [
              {
                id: "sess-live-1",
                title: "Refactor billing service",
                nick: "billing-dev",
                model: "claude-sonnet-4-5",
                last_ms: 1700000005000,
                size_bytes: 2048,
              },
            ],
          };
        case "project_session_messages":
          return {
            session_id: "sess-live-1",
            messages: [
              { id: "u-0", role: "user", content: "Please audit the Stripe webhook handler", at_ms: 1700000001000 },
              { id: "a-1", role: "assistant", content: "Audited webhook signature verification — all checks pass.", at_ms: 0 },
            ],
            truncated: false,
          };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);

    expect(await screen.findByText(/Opened sample-project/i)).toBeInTheDocument();
    expect((await screen.findAllByText(/billing-dev · Refactor billing service/i)).length).toBeGreaterThanOrEqual(1);
    expect(await screen.findByText(/Please audit the Stripe webhook handler/i)).toBeInTheDocument();
    expect(await screen.findByText(/Audited webhook signature verification/i)).toBeInTheDocument();

    // All 6 multitool dashboard tabs live in the left rail and share the persistent embed=shell live dashboard
    fireEvent.click(screen.getByRole("button", { name: /^Updates$/i }));
    const dashFrame = await screen.findByTitle(/sample-project · Live Project Dashboard/i);
    expect(dashFrame.getAttribute("src")).toContain("http://127.0.0.1:40725/dashboard/project/proj-1?token=abc&embed=shell&tab=updates");

    fireEvent.click(screen.getByRole("button", { name: /^Mind maps$/i }));
    expect(dashFrame).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: /^Flowcharts$/i }));
    expect(dashFrame).toBeVisible();
  });

  it("renders GFM Markdown with code blocks and executes live chat_send + streaming + approval", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    let sentTabId = 0;
    let pollCount = 0;
    const answers: string[] = [];

    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/workspace/live-app",
            name: "live-app",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: false,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 0, active_monitors: 0 } };
        case "graph_snapshot":
          return { connected: true, maps: [] };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return {
            connected: true,
            current: { provider: "agy", model: "gemini-4-neon-medium" },
            adapters: [{ adapter: "agy", models: ["gemini-4-neon-medium"] }],
          };
        case "project_sessions":
          return { sessions: [] };
        case "chat_send": {
          const req = args?.req as { tab_id: number; text: string };
          sentTabId = req.tab_id;
          return { ok: true, mode: "owned", tab_id: sentTabId, session_id: "live-s-1" };
        }
        case "chat_poll_events": {
          pollCount += 1;
          if (pollCount === 1) {
            return {
              last_seq: 3,
              events: [
                { seq: 1, event: { kind: "turn_started", tab: sentTabId, model: "gemini-4-neon-medium" } },
                {
                  seq: 2,
                  event: {
                    kind: "text",
                    tab: sentTabId,
                    text: "**Status**: ready\n\n```ts\nconst ok = true;\n```",
                  },
                },
                {
                  seq: 3,
                  event: {
                    kind: "ask",
                    tab: sentTabId,
                    call: { id: "c1", name: "run_command", input: { cmd: "cargo test" } },
                  },
                },
              ],
            };
          }
          if (pollCount === 2) {
            return {
              last_seq: 4,
              events: [{ seq: 4, event: { kind: "turn_finished", tab: sentTabId } }],
            };
          }
          return { last_seq: 4, events: [] };
        }
        case "chat_answer": {
          answers.push(String(args?.answer ?? ""));
          return { ok: true };
        }
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);
    await screen.findByText(/Opened live-app/i);

    const composer = screen.getByLabelText(/message composer/i);
    fireEvent.change(composer, { target: { value: "Check build status" } });
    fireEvent.submit(composer.closest("form")!);

    // Verify rendered Markdown (bold text + code block Copy button) and inline Approval card
    expect(await screen.findByText("Status")).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: /copy code/i })).toBeInTheDocument();
    expect(await screen.findByTestId("pending-ask-card")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /allow once/i }));
    expect(answers).toContain("once");
  });

  it("renders expandable tool cards, framed hook/callback cards, collapsible thinking, live activity & sidebar search/pin/rename", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/workspace/rich-app",
            name: "rich-app",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: true,
            has_hooks: true,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 1, active_monitors: 1 } };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return { connected: true, adapters: [{ adapter: "agy", models: ["gemini-4-neon-medium"] }] };
        case "project_sessions":
          return {
            sessions: [
              {
                id: "rich-s1",
                title: "Debug auth flow",
                nick: "arch",
                adapter: "agy",
                model: "gemini-4-neon-medium",
                live: true,
                running: true,
                last_ms: Date.now(),
                size_bytes: 4096,
              },
            ],
          };
        case "project_session_messages":
          return {
            session_id: "rich-s1",
            messages: [
              { id: "h-1", role: "hook", point: "SessionStart", label: "workflow-spec", outcome: "reminder", content: "Read agent_workflow.md" },
              { id: "u-1", role: "user", content: "Inspect auth.rs", at_ms: Date.now() },
              {
                id: "t-c1",
                call_id: "c1",
                role: "tool",
                label: "flowchart_add",
                content: "Step 1",
                input: '{"map": 321, "text": "Step 1"}',
                output: "node added",
                status: "done",
                map_tab: "flowcharts",
                map_id: 321,
              },
              { id: "cb-1", role: "callback", kind: "monitor", label: "monitor:ci", content: "CI passed" },
              { id: "cb-2", role: "callback", kind: "telegram", label: "telegram", content: "Looks great" },
              { id: "a-1", role: "assistant", content: "Done checking auth.", thinking: "Verified token signature." },
            ],
            activity: {
              running: true,
              phase: "thinking",
              live_thinking: "Planning next verification step…",
            },
            truncated: false,
          };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);

    // Framed hook & color-coded callback cards
    expect(await screen.findByTestId("hook-card")).toBeInTheDocument();
    expect(screen.getByTestId("callback-card-monitor")).toBeInTheDocument();
    expect(screen.getByTestId("callback-card-telegram")).toBeInTheDocument();

    // Expandable tool call card shows Input & Output on click
    const toolBtn = screen.getByRole("button", { name: /tool call flowchart_add/i });
    fireEvent.click(toolBtn);
    expect(screen.getByText(/node added/i)).toBeInTheDocument();
    expect(screen.getByText(/Open Flowchart #321/i)).toBeInTheDocument();

    // Live activity bar shows Thinking…
    expect(screen.getByTestId("live-activity-bar")).toHaveTextContent(/Thinking/i);

    // Multi-select message bar works
    fireEvent.click(screen.getByRole("button", { name: /^Select message$/i }));
    expect(screen.getByTestId("multi-select-bar")).toBeInTheDocument();

    // Sidebar auto-collapses when a real session opens — expand it to verify search & Pin
    if (!screen.queryByLabelText(/search chats/i)) {
      fireEvent.click(screen.getByRole("button", { name: /Toggle chats sidebar/i }));
    }
    const search = screen.getByLabelText(/search chats/i);
    fireEvent.change(search, { target: { value: "Debug auth" } });
    expect(screen.getAllByText(/Debug auth flow/i).length).toBeGreaterThanOrEqual(1);
    fireEvent.click(screen.getByRole("button", { name: /pin chat/i }));
    expect(screen.getByText(/^Pinned$/i)).toBeInTheDocument();
  });

  it("attaches images and files via paperclip picker, removes chips, and sends attachments via chat_send", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    let sentAttachments: string[] = [];

    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_attachments":
          return [
            {
              path: "/tmp/screen.png",
              name: "screen.png",
              size_bytes: 2048,
              is_image: true,
              mime: "image/png",
              preview_url: "data:image/png;base64,iVBORw0KGgo=",
            },
            {
              path: "/tmp/spec.md",
              name: "spec.md",
              size_bytes: 512,
              is_image: false,
              mime: "text/markdown",
            },
          ];
        case "chat_send": {
          const req = args?.req as { attachments?: string[] };
          sentAttachments = req.attachments ?? [];
          return { ok: true, mode: "owned", tab_id: 1, session_id: "att-s1" };
        }
        case "chat_poll_events":
          return { events: [], last_seq: 0 };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);

    // Click paperclip button to attach files
    fireEvent.click(screen.getByRole("button", { name: /attach files or images/i }));
    expect(await screen.findByTestId("pending-attachments")).toBeInTheDocument();
    expect(screen.getByText("screen.png")).toBeInTheDocument();
    expect(screen.getByText("spec.md")).toBeInTheDocument();

    // Remove spec.md chip
    fireEvent.click(screen.getByRole("button", { name: /remove attachment spec\.md/i }));
    expect(screen.queryByText("spec.md")).not.toBeInTheDocument();

    // Send with remaining image attachment
    const composer = screen.getByLabelText(/message composer/i);
    fireEvent.change(composer, { target: { value: "Review this screenshot" } });
    fireEvent.submit(composer.closest("form")!);

    expect((await screen.findAllByText("Review this screenshot")).length).toBeGreaterThanOrEqual(1);
    expect(sentAttachments).toEqual(["/tmp/screen.png"]);
  });

  it("supports v2 ⌘K Command Palette, grouped 16-tab Settings Control Center with 0 native selects, and live __ULTIMATOOL_DEBUG__ control", async () => {
    const { container } = render(<App />);

    // Open Command Palette via titlebar trigger
    fireEvent.click(screen.getByRole("button", { name: /open command palette/i }));
    const searchInput = screen.getByLabelText(/search commands, chats, maps, settings/i);
    fireEvent.change(searchInput, { target: { value: "Behaviour" } });
    fireEvent.keyDown(searchInput, { key: "Enter" });

    // Landed on Settings -> Behaviour with grouped CORE / INTERFACE / WORKSPACE sidebar
    expect(await screen.findByText("CORE")).toBeInTheDocument();
    expect(screen.getByText("INTERFACE")).toBeInTheDocument();
    expect(screen.getByText("WORKSPACE")).toBeInTheDocument();
    expect(screen.getByText(/Add Message Hook/i)).toBeInTheDocument();

    // Zero native <select> elements anywhere in the v2 Control Center
    expect(container.querySelectorAll("select").length).toBe(0);

    // Live __ULTIMATOOL_DEBUG__ state inspection & mutation
    const dbg = (window as unknown as {
      __ULTIMATOOL_DEBUG__: {
        getState: () => Record<string, unknown>;
        apply: (cmd: Record<string, unknown>) => void;
      };
    }).__ULTIMATOOL_DEBUG__;
    expect(dbg).toBeDefined();
    expect(dbg.getState().active_tab).toBe("settings");
    expect(dbg.getState().settings_section).toBe("Behaviour");

    dbg.apply({ theme: "light", tab: "flowcharts" });
    expect(await screen.findByRole("heading", { name: /flowcharts/i })).toBeInTheDocument();
    expect(document.documentElement.getAttribute("data-theme")).toBe("light");
  });

  it("renders live inline SVG Flowchart and radial Mind Map previews inside chat and jumps to full canvas", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/workspace/maps-app",
            name: "maps-app",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: true,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 2, active_monitors: 0 } };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return { connected: true, adapters: [{ adapter: "agy", models: ["gemini-4-neon-medium"] }] };
        case "project_sessions":
          return {
            sessions: [
              { id: "map-s1", title: "Ultimatool v2 Architecture", adapter: "agy", model: "gemini-4-neon-medium", live: true, running: false, last_ms: Date.now() },
            ],
          };
        case "project_session_messages":
          return {
            session_id: "map-s1",
            messages: [
              { id: "t-fc", call_id: "c-fc", role: "tool", label: "flowchart_add", content: "Visual QA", status: "done", map_tab: "flowcharts", map_id: 323 },
              { id: "t-mm", call_id: "c-mm", role: "tool", label: "mindmap_add", content: "AGY Graphite UI", status: "done", map_tab: "mindmaps", map_id: 322 },
            ],
            activity: { running: false, phase: "idle" },
            truncated: false,
          };
        case "project_map_preview": {
          const mapId = Number(args?.mapId ?? 0);
          if (mapId === 323) {
            return {
              connected: true,
              found: true,
              id: 323,
              kind: "flowchart",
              title: "CON-248 Redesign Plan",
              direction: "right",
              root: 1,
              nodes: [
                { id: 1, kind: "topic", text: "CON-248 Redesign Plan", state: "open" },
                { id: 2, kind: "start", text: "Start", state: "done" },
                { id: 3, kind: "process", text: "Design System", state: "done" },
                { id: 4, kind: "process", text: "Visual QA", state: "open" },
                { id: 5, kind: "end", text: "End", state: "open" },
              ],
              edges: [{ from: 2, to: 3 }, { from: 3, to: 4 }, { from: 4, to: 5 }],
            };
          }
          return {
            connected: true,
            found: true,
            id: 322,
            kind: "mindmap",
            title: "v2 Architecture",
            root: 1,
            nodes: [
              { id: 1, kind: "topic", text: "Ultimatool v2", state: "open" },
              { id: 2, kind: "decision", text: "AGY Graphite UI", state: "done" },
              { id: 3, kind: "fact", text: "Engineering Grid", state: "done" },
              { id: 4, kind: "task", text: "CLI Screenshot", state: "open" },
            ],
            edges: [],
          };
        }
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);

    // Both inline SVG Flowchart and inline radial Mind Map render inside chat
    expect(await screen.findByTestId("inline-map-card-flowchart")).toBeInTheDocument();
    expect(await screen.findByTestId("inline-map-card-mindmap")).toBeInTheDocument();
    expect(screen.getByText(/Flowchart #323 · CON-248 Redesign Plan/i)).toBeInTheDocument();
    expect(screen.getByText(/Mind Map #322 · v2 Architecture/i)).toBeInTheDocument();

    // Clicking "Open Full Canvas" switches directly to the Flowcharts tab
    fireEvent.click(screen.getByRole("button", { name: /open full canvas/i }));
    expect(await screen.findByRole("heading", { name: /flowcharts/i })).toBeInTheDocument();
  });

  it("attaches to a shared TUI session via chat_attach and streams bidirectional user_message + assistant replies live (CON-249)", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    let attachedTabId = 0;
    let pollCount = 0;
    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/workspace/shared-app",
            name: "shared-app",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: false,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 0, active_monitors: 0 } };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return { connected: true, adapters: [{ adapter: "agy", models: ["gemini-4-neon-medium"] }] };
        case "project_sessions":
          return {
            sessions: [
              { id: "shared-s1", title: "Co-edit session", nick: "arch", adapter: "agy", model: "gemini-4-neon-medium", live: true, running: false, last_ms: Date.now() },
            ],
          };
        case "project_session_messages":
          return {
            session_id: "shared-s1",
            messages: [{ id: "u-init", role: "user", content: "Initial message", at_ms: Date.now() - 5000 }],
            activity: { running: false, phase: "idle" },
            truncated: false,
          };
        case "chat_attach":
          attachedTabId = Number(args?.tabId ?? 100);
          return { ok: true, mode: "shared", attached: false, session_id: "shared-s1", tab_id: attachedTabId };
        case "chat_poll_events":
          pollCount += 1;
          if (pollCount === 1 && attachedTabId > 0) {
            return {
              last_seq: 3,
              events: [
                { seq: 1, event: { kind: "user_message", tab: attachedTabId, text: "Sent live from TUI!" } },
                { seq: 2, event: { kind: "text", tab: attachedTabId, text: "Mirrored reply in both windows." } },
                { seq: 3, event: { kind: "turn_finished", tab: attachedTabId } },
              ],
            };
          }
          return { last_seq: 3, events: [] };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);

    expect(await screen.findByText(/Live · Shared/i)).toBeInTheDocument();
    expect(await screen.findByText("Sent live from TUI!")).toBeInTheDocument();
    expect(await screen.findByText("Mirrored reply in both windows.")).toBeInTheDocument();
  });

  it("displays Native Computer Use status and toggles Emergency Kill-Switch in Settings > Tools (CON-250)", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    let stopped = false;
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "settings_snapshot":
          return {
            tools: {
              enabled: ["read", "edit"],
              mcp_servers: ["harness"],
              chrome: { connected: true },
              computer: {
                available: true,
                stopped,
                backend: "native-linux",
                screenshot_driver: "scrot",
                input_driver: "xdotool",
                a11y_driver: "at-spi2",
              },
            },
          };
        case "computer_stop":
          stopped = true;
          return { ok: true, stopped: true };
        case "computer_resume":
          stopped = false;
          return { ok: true, stopped: false };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);

    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));
    fireEvent.click(await screen.findByRole("button", { name: /^Tools$/i }));

    expect(await screen.findByTestId("computer-use-card")).toBeInTheDocument();
    expect(screen.getByText("native-linux")).toBeInTheDocument();
    expect(screen.getByText("at-spi2")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /emergency stop computer use/i }));
    expect(await screen.findByText(/Paused \(Kill-Switch\)/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /resume computer use/i }));
    expect(await screen.findByText(/^Ready$/i)).toBeInTheDocument();
  });

  it("auto-restores project, session, theme and notifies callback_url on one-shot relaunch handoff (CON-251)", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    const callbacks: Array<{ callbackUrl: string; label: string; text: string }> = [];
    const attached: string[] = [];

    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "take_relaunch_state":
          return {
            project_root: "/workspace/reloaded-app",
            session_id: "sess-target-2",
            active_tab: "chat",
            theme: "light",
            callback_url: "http://127.0.0.1:40725/callback/test-cb",
            created_at_ms: Date.now(),
          };
        case "inspect_project":
          return {
            root: "/workspace/reloaded-app",
            name: "reloaded-app",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: false,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 0, active_monitors: 0 } };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return { connected: true, adapters: [] };
        case "project_dashboard_url":
          return { connected: true, url: null };
        case "project_sessions":
          return {
            sessions: [
              { id: "sess-other-1", title: "Other chat", last_ms: 1700000001000, size_bytes: 100 },
              { id: "sess-target-2", title: "Reload target session", nick: "arch", live: true, last_ms: 1700000002000, size_bytes: 200 },
            ],
          };
        case "project_session_messages":
          return {
            session_id: String(args?.sessionId ?? ""),
            messages: [
              { id: "u-r1", role: "user", content: "Rebuild Ultimatool and auto-attach", at_ms: 1700000001000 },
            ],
            truncated: false,
          };
        case "chat_attach":
          attached.push(String(args?.sessionId ?? ""));
          return { ok: true, mode: "shared", attached: false, session_id: String(args?.sessionId ?? "") };
        case "chat_poll_events":
          return { last_seq: 0, events: [] };
        case "notify_relaunch_callback":
          callbacks.push({
            callbackUrl: String(args?.callbackUrl ?? ""),
            label: String(args?.label ?? ""),
            text: String(args?.text ?? ""),
          });
          return { ok: true, status: "HTTP/1.1 200 OK" };
        default:
          return null;
      }
    });

    render(<App />);
    expect(await screen.findByText(/Rebuild Ultimatool and auto-attach/i)).toBeInTheDocument();
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(attached).toContain("sess-target-2");
    expect(callbacks.length).toBe(1);
    expect(callbacks[0].callbackUrl).toBe("http://127.0.0.1:40725/callback/test-cb");
    expect(callbacks[0].label).toBe("ultimatool-reload");
    expect(callbacks[0].text).toContain("sess-target-2");
  });

  it("keeps idle sessions free of false Thinking/Stop indicators and supports Telegram-style full-chat drag-and-drop", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/workspace/idle-app",
            name: "idle-app",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: false,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 0, active_monitors: 0 } };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return { connected: true, adapters: [] };
        case "project_dashboard_url":
          return { connected: true, url: null };
        case "project_sessions":
          return {
            sessions: [
              { id: "idle-s1", title: "Finished chat", adapter: "agy", model: "gemini-4-neon-medium", live: true, running: false, last_ms: Date.now(), size_bytes: 512 },
            ],
          };
        case "project_session_messages":
          return {
            session_id: "idle-s1",
            messages: [
              { id: "u-1", role: "user", content: "Hi", at_ms: Date.now() },
              { id: "a-1", role: "assistant", content: "Finished reply!", at_ms: Date.now() },
            ],
            activity: { running: false, phase: "idle" },
            truncated: false,
          };
        case "chat_attach":
          return { ok: true, mode: "owned", attached: false, session_id: "idle-s1" };
        case "chat_poll_events":
          return { last_seq: 0, events: [] };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);
    expect(await screen.findByText(/Finished reply!/i)).toBeInTheDocument();

    // Idle session must NOT display Thinking... banner or Stop button
    expect(screen.queryByTestId("live-activity-bar")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Stop$/i })).not.toBeInTheDocument();

    // Drag & drop onto the full chat pane (outside the composer) shows overlay & attaches file
    const chatPane = screen.getByTestId("chat-workspace-pane");
    const droppedFile = new File(["hello world"], "notes.txt", { type: "text/plain" });
    fireEvent.dragEnter(chatPane, { dataTransfer: { files: [droppedFile] } });
    expect(screen.getByTestId("chat-drop-overlay")).toBeInTheDocument();

    fireEvent.drop(chatPane, { dataTransfer: { files: [droppedFile] } });
    expect(screen.queryByTestId("chat-drop-overlay")).not.toBeInTheDocument();
    expect(await screen.findByTestId("pending-attachments")).toBeInTheDocument();
    expect(screen.getByText("notes.txt")).toBeInTheDocument();
  });

  it("preserves per-chat composer drafts across sidebar/rail navigation and persists them in localStorage", async () => {
    render(<App />);
    const composer = screen.getByLabelText(/message composer/i) as HTMLTextAreaElement;
    fireEvent.change(composer, { target: { value: "Long unsent draft text" } });
    expect(composer.value).toBe("Long unsent draft text");

    // Navigate away to Settings and Journal via the left rail
    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));
    expect(screen.getByRole("button", { name: /^Provider$/i })).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole("button", { name: /^Journal$/i })[0]);
    fireEvent.click(screen.getByRole("button", { name: /^Chat$/i }));

    // Draft must still be intact!
    expect((screen.getByLabelText(/message composer/i) as HTMLTextAreaElement).value).toBe("Long unsent draft text");

    // Create a second chat, verify its draft is empty, then switch back to first chat
    fireEvent.click(screen.getAllByRole("button", { name: /^New Chat$/i })[0]);
    expect((screen.getByLabelText(/message composer/i) as HTMLTextAreaElement).value).toBe("");
    fireEvent.change(screen.getByLabelText(/message composer/i), { target: { value: "Second chat draft" } });

    // Persisted in localStorage (after debounced write)
    await waitFor(() => {
      const saved = JSON.parse(localStorage.getItem("ultimatool-chat-drafts") || "{}");
      expect(Object.values(saved)).toContain("Long unsent draft text");
      expect(Object.values(saved)).toContain("Second chat draft");
    });
  });

  it("renders strictly one in-place InlineMapCard per mapId and keeps Plan Approve/Reject pinned at bottom after turn_finished", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    let pollCount = 0;
    const answers: string[] = [];
    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/workspace/map-dedup",
            name: "map-dedup",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: true,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 1, active_monitors: 0 } };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return { connected: true, adapters: [] };
        case "project_dashboard_url":
          return { connected: true, url: null };
        case "project_sessions":
          return {
            sessions: [
              { id: "plan-s1", title: "Plan session", adapter: "agy", model: "gemini-4-neon-medium", live: true, running: false, last_ms: Date.now(), size_bytes: 512 },
            ],
          };
        case "project_session_messages":
          return {
            session_id: "plan-s1",
            messages: [
              { id: "t-1", call_id: "c1", role: "tool", label: "flowchart_new", content: "Plan", status: "done", map_tab: "flowcharts", map_id: 332 },
              { id: "t-2", call_id: "c2", role: "tool", label: "flowchart_add", content: "Step 1", status: "done", map_tab: "flowcharts", map_id: 332 },
              { id: "t-3", call_id: "c3", role: "tool", label: "flowchart_add", content: "Step 2", status: "done", map_tab: "flowcharts", map_id: 332 },
            ],
            activity: { running: false, phase: "idle" },
            truncated: false,
          };
        case "project_map_preview":
          return {
            connected: true,
            found: true,
            id: 332,
            kind: "flowchart",
            title: "Plan #332",
            nodes: [
              { id: 1, kind: "start", text: "Start", state: "done" },
              { id: 2, kind: "process", text: "Step 1", state: "open" },
            ],
            edges: [{ from: 1, to: 2 }],
          };
        case "chat_attach":
          return { ok: true, mode: "shared", attached: false, session_id: "plan-s1" };
        case "chat_poll_events": {
          pollCount += 1;
          if (pollCount === 1) {
            return {
              last_seq: 2,
              events: [
                {
                  seq: 1,
                  event: {
                    kind: "ask",
                    tab: 100,
                    call: { id: "plan-ask-1", name: "mcp_mode_plan_exit", input: { flowchart: 332, plan: "Fix 4 UX items" } },
                  },
                },
                { seq: 2, event: { kind: "turn_finished", tab: 100 } },
              ],
            };
          }
          return { last_seq: 2, events: [] };
        }
        case "chat_answer":
          answers.push(String(args?.answer ?? ""));
          return { ok: true };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);

    // Wait for the single InlineMapCard to load — strictly 1 card even with 3 tool calls on map 332!
    const cards = await screen.findAllByTestId("inline-map-card-flowchart");
    expect(cards.length).toBe(1);

    // Pinned plan approval bar survives turn_finished and exposes Approve Plan / Reject
    const askCard = await screen.findByTestId("pending-ask-card");
    expect(askCard).toBeInTheDocument();
    const approveBtn = screen.getByRole("button", { name: /Approve Plan/i });
    expect(approveBtn).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Reject$/i })).toBeInTheDocument();

    fireEvent.click(approveBtn);
    expect(answers).toContain("once");
  });

  it("renders inline deduplicated Telegram callback cards, clean Thinking… without adapter name, and respects free-scroll when scrolled up", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/workspace/ux-polish",
            name: "ux-polish",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: false,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 0, active_monitors: 0 } };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return { connected: true, adapters: [] };
        case "project_dashboard_url":
          return { connected: true, url: null };
        case "project_sessions":
          return {
            sessions: [
              { id: "ux-s1", title: "UX session", adapter: "agy", model: "gemini-4-neon-medium", live: true, running: true, last_ms: Date.now(), size_bytes: 512 },
            ],
          };
        case "project_session_messages":
          return {
            session_id: "ux-s1",
            messages: [
              { id: "cb-tg", role: "callback", kind: "telegram", label: "telegram", content: "тест", at_ms: Date.now() },
            ],
            activity: { running: true, phase: "thinking", live_thinking: "Checking…" },
            truncated: false,
          };
        case "chat_attach":
          return { ok: true, mode: "shared", attached: true, session_id: "ux-s1" };
        case "chat_poll_events":
          return { last_seq: 0, events: [] };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);

    // Telegram callback card renders inline without duplicating "telegram" next to "TELEGRAM"
    const tgCard = await screen.findByTestId("callback-card-telegram");
    expect(tgCard.textContent).toContain("TELEGRAM");
    expect(tgCard.textContent).toContain("тест");
    expect(tgCard.textContent).not.toMatch(/TELEGRAM\s*telegram/i);

    // Activity bar shows clean "Thinking…" with NO adapter/CLI name ("Antigravity")
    const actBar = screen.getByTestId("live-activity-bar");
    expect(actBar.textContent).toContain("Thinking");
    expect(actBar.textContent).not.toContain("Antigravity");

    // Scrolling up shows the "Jump to bottom" button and stops auto-yanking
    const scroller = screen.getByTestId("messages-scroll-container");
    Object.defineProperty(scroller, "scrollHeight", { value: 2000, configurable: true });
    Object.defineProperty(scroller, "clientHeight", { value: 600, configurable: true });
    scroller.scrollTop = 200;
    fireEvent.scroll(scroller);
    expect(screen.getByTestId("jump-to-bottom")).toBeInTheDocument();
  });

  it("auto-collapses sidebar after selecting a chat and aggregates multi-project open chat tabs", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    let pickStep = 0;

    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder": {
          pickStep += 1;
          if (pickStep === 1) {
            return {
              root: "/workspace/proj-alpha",
              name: "proj-alpha",
              exists: true,
              has_harness: true,
              has_journal: true,
              has_maps: false,
              has_hooks: false,
              has_protocols: false,
            };
          }
          return {
            root: "/workspace/proj-beta",
            name: "proj-beta",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: false,
            has_hooks: false,
            has_protocols: false,
          };
        }
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 0, active_monitors: 0 } };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return { connected: true, adapters: [] };
        case "project_dashboard_url":
          return { connected: true, url: null };
        case "project_sessions": {
          const ctx = args?.ctx as { root?: string } | undefined;
          if (ctx?.root === "/workspace/proj-beta") {
            return {
              sessions: [
                { id: "beta-1", title: "Beta sync chat", adapter: "agy", model: "gemini-4-neon-medium", live: true, running: false, last_ms: Date.now(), size_bytes: 256 },
              ],
            };
          }
          return {
            sessions: [
              { id: "alpha-1", title: "Alpha main chat", adapter: "agy", model: "gemini-4-neon-medium", live: true, running: false, last_ms: Date.now(), size_bytes: 256 },
              { id: "alpha-2", title: "Alpha second chat", adapter: "agy", model: "gemini-4-neon-medium", live: false, running: false, last_ms: Date.now() - 1000, size_bytes: 128 },
            ],
          };
        }
        case "project_session_messages": {
          const sid = String(args?.sessionId ?? "");
          return {
            session_id: sid,
            messages: [{ id: `m-${sid}`, role: "assistant", content: `Messages for ${sid}`, at_ms: Date.now() }],
            activity: { running: false, phase: "idle" },
            truncated: false,
          };
        }
        case "chat_attach":
          return { ok: true, mode: "shared", attached: false, session_id: String(args?.sessionId ?? "") };
        case "chat_poll_events":
          return { last_seq: 0, events: [] };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);

    // Open proj-alpha -> auto-collapses sidebar on session open; expand to pick Alpha second chat
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);
    expect(await screen.findByText(/Messages for alpha-1/i)).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByTestId("chats-sidebar")).not.toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /Toggle chats sidebar/i }));
    // Click Alpha second chat in sidebar -> opens in a new tab AND auto-collapses the sidebar!
    fireEvent.click(screen.getAllByRole("button", { name: /Alpha second chat/i })[0]);
    expect(await screen.findByText(/Messages for alpha-2/i)).toBeInTheDocument();
    expect(screen.queryByTestId("chats-sidebar")).not.toBeInTheDocument();

    // Expand sidebar, open proj-beta, and click Beta sync chat -> opens in a 3rd tab under a 2nd project group
    fireEvent.click(screen.getByRole("button", { name: /Toggle chats sidebar/i }));
    expect(screen.getByTestId("chats-sidebar")).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);
    const betaChatBtns = await screen.findAllByRole("button", { name: /Beta sync chat/i });
    fireEvent.click(betaChatBtns[0]);
    expect(await screen.findByText(/Messages for beta-1/i)).toBeInTheDocument();
    expect(screen.queryByTestId("chats-sidebar")).not.toBeInTheDocument();

    // Verify top tab bar aggregates open tabs into 2 project groups (proj-alpha & proj-beta)
    const groups = screen.getAllByTestId("tab-project-group");
    expect(groups.length).toBe(2);
    expect(groups[0].textContent).toContain("proj-alpha");
    expect(groups[1].textContent).toContain("proj-beta");

    // Close Beta sync chat tab -> switches back to Alpha tab
    fireEvent.click(screen.getByRole("button", { name: /Close tab Beta sync chat/i }));
    expect(screen.getAllByTestId("tab-project-group").length).toBe(1);
    expect(await screen.findByText(/Messages for alpha-2/i)).toBeInTheDocument();
  });

  it("renders utilitarian Project Inspector with Todos browsing, full expand, inline Edit and Delete", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    let todos = [
      {
        id: 2936,
        category: "todo",
        body: "Redesign Project Inspector\nFull detailed multi-line specification here.",
        tags: ["ultimatool", "inspector"],
        flags: [{ flag: "todo", open: true }],
        open: true,
      },
      {
        id: 2938,
        category: "todo",
        body: "Pin active plan flowchart at top of chat",
        tags: ["flowcharts"],
        flags: [{ flag: "todo", open: true }],
        open: true,
      },
    ];
    const editedCalls: Array<{ id: number; body: string }> = [];
    const deletedIds: number[] = [];

    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/workspace/insp-app",
            name: "insp-app",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: false,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 0, active_monitors: 0 } };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return { connected: true, adapters: [] };
        case "project_dashboard_url":
          return { connected: true, url: null };
        case "project_sessions":
          return { sessions: [] };
        case "journal_browse":
          return { connected: true, total: todos.length, entries: todos };
        case "journal_get_entry": {
          const id = Number(args?.id ?? 0);
          return todos.find((t) => t.id === id) ?? null;
        }
        case "journal_edit_entry": {
          const id = Number(args?.id ?? 0);
          const body = String(args?.body ?? "");
          editedCalls.push({ id, body });
          todos = todos.map((t) => (t.id === id ? { ...t, body } : t));
          return todos.find((t) => t.id === id) ?? null;
        }
        case "journal_delete_entry": {
          const id = Number(args?.id ?? 0);
          deletedIds.push(id);
          todos = todos.filter((t) => t.id !== id);
          return { id, deleted: true };
        }
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);
    await screen.findByText(/Opened insp-app/i);

    // Open Project Inspector
    fireEvent.click(screen.getByRole("button", { name: /Toggle project inspector/i }));
    expect(await screen.findByTestId("inspector-todo-2936")).toBeInTheDocument();

    // Click todo #2936 to expand its full multi-line description
    fireEvent.click(screen.getByText(/Redesign Project Inspector/i));
    expect(await screen.findByText(/Full detailed multi-line specification here/i)).toBeInTheDocument();

    // Inline Edit todo #2936 and Save
    fireEvent.click(screen.getByRole("button", { name: /Edit todo #2936/i }));
    const editArea = await screen.findByLabelText(/Edit body for todo #2936/i);
    fireEvent.change(editArea, { target: { value: "Updated Inspector Todo Body" } });
    fireEvent.click(screen.getByRole("button", { name: /^Save$/i }));
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: /^Save$/i })).not.toBeInTheDocument();
    });
    expect(screen.getByText(/Updated Inspector Todo Body/i)).toBeInTheDocument();
    expect(editedCalls[0]).toEqual({ id: 2936, body: "Updated Inspector Todo Body" });

    // Delete todo #2938
    fireEvent.click(screen.getByRole("button", { name: /Delete todo #2938/i }));
    expect(deletedIds).toContain(2938);
  });

  it("pins the active Debug Pipeline plan flowchart at the top of the chat and highlights the executing node", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/workspace/planbar-app",
            name: "planbar-app",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: true,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_dashboard_snapshot":
          return { connected: true, kanban: { pending: [], in_progress: [], verified: [] }, kpis: { maps_count: 1, active_monitors: 0 } };
        case "hooks_list":
          return { hooks: [] };
        case "authorized_models":
          return { connected: true, adapters: [] };
        case "project_dashboard_url":
          return { connected: true, url: null };
        case "project_sessions":
          return {
            sessions: [
              { id: "pb-s1", title: "Active plan run", adapter: "agy", model: "gemini-4-neon-medium", live: true, running: true, last_ms: Date.now(), size_bytes: 256 },
            ],
          };
        case "project_session_messages":
          return {
            session_id: "pb-s1",
            messages: [{ id: "u-1", role: "user", content: "Run plan", at_ms: Date.now() }],
            activity: { running: true, phase: "thinking" },
            truncated: false,
          };
        case "project_active_plan":
          return {
            connected: true,
            active: true,
            map_id: 336,
            title: "Ultimatool v2.1 UX Plan",
            state: "running",
            step_index: 2,
            step_total: 3,
            active_node_id: 2376,
            nodes: [
              { id: 2374, kind: "start", text: "Start", state: "done" },
              { id: 2375, kind: "process", text: "1. Project Tabs", state: "done" },
              { id: 2376, kind: "process", text: "2. Project Inspector", state: "open", active: true },
              { id: 2378, kind: "process", text: "3. Pinned Plan Bar", state: "open" },
              { id: 2379, kind: "end", text: "Done", state: "open" },
            ],
            edges: [],
          };
        case "chat_attach":
          return { ok: true, mode: "shared", attached: true, session_id: "pb-s1" };
        case "chat_poll_events":
          return { last_seq: 0, events: [] };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);

    const bar = await screen.findByTestId("pinned-plan-bar");
    expect(bar).toBeInTheDocument();
    expect(bar.textContent).toContain("Flowchart #336");
    expect(bar.textContent).toContain("Step 2 of 3 active");

    const activeNode = screen.getByTestId("plan-node-2376");
    expect(activeNode.getAttribute("data-active")).toBe("true");
    expect(activeNode.textContent).toContain("ACTIVE");
    expect(screen.getByTestId("plan-node-2375").getAttribute("data-active")).toBe("false");

    // Manual × close button dismisses PinnedPlanBar cleanly
    fireEvent.click(screen.getByTestId("dismiss-pinned-plan"));
    await waitFor(() => {
      expect(screen.queryByTestId("pinned-plan-bar")).toBeNull();
    });
  });

  it("allows editing default Provider/Model/PromptLoad in Settings via custom SelectMenu with 0 native selects", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    const savedPatches: Array<Record<string, unknown>> = [];

    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "settings_snapshot":
          return {
            config_path: "/home/dev/.config/harness-multitool/config.toml",
            provider: { provider: "chatgpt", model: "gpt-6.1-sol", prompt_load: "medium" },
            policy: { plan_first: "remind" },
          };
        case "save_settings_defaults": {
          const patch = (args?.patch as Record<string, unknown>) ?? {};
          savedPatches.push(patch);
          return {
            config_path: "/home/dev/.config/harness-multitool/config.toml",
            provider: {
              provider: String(patch.provider ?? "chatgpt"),
              model: String(patch.model ?? "gpt-6.1-sol"),
              prompt_load: String(patch.prompt_load ?? "medium"),
            },
            policy: { plan_first: String(patch.plan_first ?? "remind") },
          };
        }
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);

    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));
    const providerTrigger = await screen.findByRole("button", { name: /^Default Provider$/i });
    expect(document.querySelectorAll("select").length).toBe(0);

    fireEvent.click(providerTrigger);
    fireEvent.click(screen.getByRole("option", { name: /agy \(Antigravity\)/i }));
    await waitFor(() => {
      expect(savedPatches.some((p) => p.provider === "agy")).toBe(true);
    });
  });

  it("shows slash command autocomplete and dispatches /plan, /monitors, /clear and /settings (journal#2950)", async () => {
    render(<App />);
    const composer = screen.getByLabelText("Message composer") as HTMLTextAreaElement;

    // Typing `/` opens slash autocomplete menu
    fireEvent.change(composer, { target: { value: "/pl" } });
    const slashMenu = await screen.findByTestId("slash-menu");
    expect(slashMenu.textContent).toContain("/plan");

    // Submitting `/plan` toggles Plan Mode and appends system confirmation card
    fireEvent.change(composer, { target: { value: "/plan" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    await screen.findByText(/Planning Pipeline enabled/i);
    expect(screen.queryByTestId("plan-mode-toggle")).toBeNull();

    // Submitting `/monitors` lists monitors
    fireEvent.change(composer, { target: { value: "/monitors" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    await screen.findByText(/No active daemon-hosted monitors/i);

    // Submitting `/clear` clears visible transcript
    fireEvent.change(composer, { target: { value: "/clear" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    await waitFor(() => {
      expect(screen.queryByText(/No active daemon-hosted monitors/i)).toBeNull();
    });

    // Submitting `/settings` navigates to Settings Control Center
    fireEvent.change(composer, { target: { value: "/settings" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    await screen.findByText(/Provider & Models/i);
  });

  it("supports interactive Core Settings (Policy/Memory limits, MCP toggle, Sync MCP, Chrome Bridge, Callbacks, journal#2951)", async () => {
    const calls: string[] = [];
    (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      calls.push(String(cmd));
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, pid: 555 };
        case "settings_snapshot":
          return {
            config_path: "/home/dev/.config/harness-multitool/config.toml",
            provider: { provider: "agy", model: "gemini-4-neon-medium", prompt_load: "medium", ollama_url: "http://127.0.0.1:11434", delegate_own: false, delegate_skip: false },
            tools: { enabled: ["read"], mcp_servers: ["github"], mcp_off: [], chrome: { connected: false }, computer: { available: true } },
            policy: { plan_first: "remind", max_tokens: 64000 },
            memory: { map_max_nodes: 200, search_max_linked: 100 },
            callbacks: { project_callbacks: ["deploy-done"] },
          };
        case "save_settings_defaults":
          return {
            provider: { provider: "agy", model: "gemini-4-neon-medium", prompt_load: "medium" },
            tools: { enabled: ["read"], mcp_servers: ["github"], mcp_off: ["github"], chrome: { connected: false }, computer: { available: true } },
            policy: { plan_first: "remind", max_tokens: (args as { patch?: { max_tokens?: number } })?.patch?.max_tokens ?? 32000 },
            memory: { map_max_nodes: 350, search_max_linked: 150 },
          };
        case "sync_mcp_servers":
          return { ok: true, synced: 2, total: 3 };
        case "install_chrome_bridge":
          return { ok: true, message: "Installed" };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));

    // Tools: Sync MCP + Install Chrome Bridge + MCP Toggle
    fireEvent.click(screen.getByRole("button", { name: /^Tools$/i }));
    fireEvent.click(await screen.findByRole("button", { name: /Sync MCP Servers/i }));
    fireEvent.click(screen.getByRole("button", { name: /Install Chrome Bridge/i }));
    fireEvent.click(screen.getByRole("switch", { name: /Toggle MCP server github/i }));

    // Policy: Edit Max Output Tokens and save
    fireEvent.click(screen.getByRole("button", { name: /^Policy$/i }));
    fireEvent.change(await screen.findByLabelText("Max Output Tokens"), { target: { value: "32000" } });
    fireEvent.click(screen.getByRole("button", { name: /Save Policy/i }));

    // Memory: Edit Map Max Nodes and save
    fireEvent.click(screen.getByRole("button", { name: /^Memory$/i }));
    fireEvent.change(await screen.findByLabelText("Map Max Nodes"), { target: { value: "350" } });
    fireEvent.click(screen.getByRole("button", { name: /Save Memory Limits/i }));

    await waitFor(() => {
      expect(calls).toContain("sync_mcp_servers");
      expect(calls).toContain("install_chrome_bridge");
      expect(calls).toContain("save_settings_defaults");
    });
  });

  it("supports all 17 Settings sections including Team, Games, Profiles and persisted Behaviour controls (journal#2952)", async () => {
    const calls: string[] = [];
    (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string) => {
      calls.push(cmd);
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, pid: 777 };
        case "settings_snapshot":
          return {
            provider: { provider: "agy", model: "gemini-4-neon-medium", prompt_load: "medium" },
            behaviour: { on_exit: "ask", on_loss: "finish-work", protocols: [] },
            games: { enabled: false, texas_holdem: true },
            profiles: ["default"],
            active_profile: "default",
            team: { remote: "", members: [] },
          };
        case "save_comms_admin_settings":
          return {
            games: { enabled: true, texas_holdem: true },
            behaviour: { on_exit: "finish-work", on_loss: "finish-work" },
          };
        case "profile_manage":
          return { ok: true, settings: { profiles: ["default", "work"], active_profile: "default" } };
        case "team_manage":
          return { ok: true, settings: { team: { remote: "", members: [{ name: "alice", admin: true }] } } };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));

    // Games toggle (scoped to Settings sidebar since Games is also in Activity Rail)
    const settingsNav = screen.getByLabelText("Settings sections");
    fireEvent.click(within(settingsNav).getByRole("button", { name: /^Games$/i }));
    fireEvent.click(await screen.findByRole("switch", { name: /Toggle Agent Games/i }));

    // Profiles add
    fireEvent.click(within(settingsNav).getByRole("button", { name: /^Profiles$/i }));
    fireEvent.change(await screen.findByLabelText("New profile name"), { target: { value: "work" } });
    fireEvent.click(screen.getByRole("button", { name: /Add Profile/i }));

    // Team (17th section) add member
    fireEvent.click(within(settingsNav).getByRole("button", { name: /^Team$/i }));
    fireEvent.change(await screen.findByLabelText("New team member name"), { target: { value: "alice" } });
    fireEvent.click(screen.getByRole("button", { name: /^Add$/i }));

    await waitFor(() => {
      expect(calls).toContain("save_comms_admin_settings");
      expect(calls).toContain("profile_manage");
      expect(calls).toContain("team_manage");
    });
  });

  it("supports LeaveView, Rooms (R), and fullscreen Zen Mode showing only the latest message + PinnedPlanBar (journal#2953 & journal#2957)", async () => {
    const calls: Array<{ cmd: string; args?: Record<string, unknown> }> = [];
    (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      calls.push({ cmd, args });
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, pid: 888 };
        case "rooms_list":
          return { rooms: [{ id: "room-1", topic: "Architecture" }] };
        case "room_read":
          return { messages: [{ from: "coder", text: "Ready to sync" }] };
        case "room_post":
          return { ok: true };
        case "session_leave":
          return { ok: true };
        case "set_window_fullscreen":
          return null;
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);

    const composer = screen.getByLabelText("Message composer") as HTMLTextAreaElement;
    // Populate 2 system cards so we can verify Zen Mode shows ONLY the latest one
    fireEvent.change(composer, { target: { value: "/plan" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    await screen.findByText(/Planning Pipeline enabled/i);

    fireEvent.change(composer, { target: { value: "/monitors" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    await screen.findByText(/No active daemon-hosted monitors/i);

    // Enter Zen Mode via button -> true OS fullscreen, iA Writer bottom-anchored editorial stack, shows ONLY latest message
    fireEvent.click(screen.getByTestId("zen-mode-trigger"));
    await screen.findByTestId("zen-exit-btn");
    expect(screen.getByTestId("zen-message-stack")).toBeInTheDocument();
    expect(screen.queryByText(/Planning Pipeline enabled/i)).toBeNull();
    expect(screen.getByText(/No active daemon-hosted monitors/i)).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "set_window_fullscreen" && c.args?.fullscreen === true)).toBe(true);

    // Exit Zen Mode
    fireEvent.click(screen.getByTestId("zen-exit-btn"));
    await waitFor(() => {
      expect(screen.queryByTestId("zen-exit-btn")).toBeNull();
    });
    expect(calls.some((c) => c.cmd === "set_window_fullscreen" && c.args?.fullscreen === false)).toBe(true);

    // Open Orchestra Rooms modal via /rooms & post message
    fireEvent.change(composer, { target: { value: "/rooms" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    const roomsModal = await screen.findByTestId("rooms-modal");
    fireEvent.change(await screen.findByLabelText("Room message"), { target: { value: "Hello room" } });
    fireEvent.click(within(roomsModal).getByRole("button", { name: /^Send$/i }));
    await waitFor(() => {
      expect(calls.some((c) => c.cmd === "room_post")).toBe(true);
    });
    fireEvent.click(screen.getByRole("button", { name: /Close rooms modal/i }));

    // Trigger LeaveView via /exit
    fireEvent.change(composer, { target: { value: "/exit" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    await screen.findByTestId("leave-modal");
    fireEvent.click(screen.getByRole("button", { name: /^Leave$/i }));
    await waitFor(() => {
      expect(calls.some((c) => c.cmd === "session_leave")).toBe(true);
    });
  });

  it("supports OAuth Sign-In/Sign-Out in Provider and Dashboard Tunnel Open/Close in Frontend (journal#2972)", async () => {
    const calls: Array<{ cmd: string; args?: Record<string, unknown> }> = [];
    (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      calls.push({ cmd, args });
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, pid: 901 };
        case "provider_auth_status":
          return {
            providers: [
              { provider: "chatgpt", label: "ChatGPT (OpenAI OAuth)", signed_in: true, method: "oauth" },
              { provider: "claude-code", label: "Claude Code", signed_in: false, method: "none" },
            ],
          };
        case "provider_oauth_login":
          return {
            ok: true,
            command: "claude login",
            auth: {
              providers: [
                { provider: "chatgpt", label: "ChatGPT (OpenAI OAuth)", signed_in: true, method: "oauth" },
                { provider: "claude-code", label: "Claude Code", signed_in: true, method: "cli" },
              ],
            },
          };
        case "provider_oauth_logout":
          return {
            ok: true,
            auth: {
              providers: [
                { provider: "chatgpt", label: "ChatGPT (OpenAI OAuth)", signed_in: false, method: "none" },
              ],
            },
          };
        case "dashboard_tunnel_action":
          return args?.action === "open"
            ? { open: true, url: "https://demo.trycloudflare.com" }
            : { open: false, url: null };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));

    // Provider OAuth Sign-In & Sign-Out
    fireEvent.click(await screen.findByRole("button", { name: /Sign in claude-code/i }));
    fireEvent.click(await screen.findByRole("button", { name: /Sign out chatgpt/i }));

    // Frontend Dashboard Tunnel Open -> Close
    const settingsNav = screen.getByLabelText("Settings sections");
    fireEvent.click(within(settingsNav).getByRole("button", { name: /^Frontend$/i }));
    fireEvent.click(await screen.findByRole("button", { name: /Open Dashboard Tunnel/i }));
    expect((await screen.findAllByText(/demo\.trycloudflare\.com/i)).length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole("button", { name: /Close Dashboard Tunnel/i }));

    await waitFor(() => {
      expect(calls.some((c) => c.cmd === "provider_oauth_login")).toBe(true);
      expect(calls.some((c) => c.cmd === "provider_oauth_logout")).toBe(true);
      expect(calls.some((c) => c.cmd === "dashboard_tunnel_action" && c.args?.action === "open")).toBe(true);
      expect(calls.some((c) => c.cmd === "dashboard_tunnel_action" && c.args?.action === "close")).toBe(true);
    });
  });

  it("supports Voice Mic recording in ChatComposer and Test Mic / Download Model in Settings > Voice (journal#2973)", async () => {
    const calls: string[] = [];
    (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string) => {
      calls.push(cmd);
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, pid: 902 };
        case "voice_transcribe_audio":
          return { ok: true, text: "dictated voice prompt" };
        case "voice_status_and_test":
          return { ok: true, summary: "STT: whisper (base) · whisper=ready" };
        case "voice_download_model":
          return { ok: true, message: "Started downloading Whisper model base" };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);

    // Click Mic button in ChatComposer -> populates composer with transcribed text
    fireEvent.click(screen.getByTestId("voice-mic-btn"));
    await waitFor(() => {
      expect((screen.getByLabelText("Message composer") as HTMLTextAreaElement).value).toContain(
        "dictated voice prompt"
      );
    });

    // Open Settings > Voice -> Test Mic & Download Model
    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));
    const settingsNav = screen.getByLabelText("Settings sections");
    fireEvent.click(within(settingsNav).getByRole("button", { name: /^Voice$/i }));
    fireEvent.click(await screen.findByRole("button", { name: /Test Voice Mic/i }));
    fireEvent.click(screen.getByRole("button", { name: /Download Whisper Model/i }));

    await waitFor(() => {
      expect(calls).toContain("voice_transcribe_audio");
      expect(calls).toContain("voice_status_and_test");
      expect(calls).toContain("voice_download_model");
    });
  });

  it("supports Router rules editor, Journal migrate & tracker token, and Settings > Chats session manager (journal#2974)", async () => {
    const calls: string[] = [];
    (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string) => {
      calls.push(cmd);
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, pid: 903 };
        case "router_rules":
          return { rules: [] };
        case "save_router_rules":
          return { ok: true, rules: [{ pattern: "code-review", provider: "agy", model: "gemini-4-neon-medium" }] };
        case "save_comms_admin_settings":
          return { journal: { backend: "sqlite", tracker: "github" } };
        case "journal_migrate":
          return { ok: true };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));
    const settingsNav = screen.getByLabelText("Settings sections");

    // Router rules add
    fireEvent.click(within(settingsNav).getByRole("button", { name: /^Router$/i }));
    fireEvent.change(await screen.findByLabelText("Router rule pattern"), { target: { value: "code-review" } });
    fireEvent.click(screen.getByRole("button", { name: /Add Router Rule/i }));

    // Journal tracker token
    fireEvent.click(within(settingsNav).getByRole("button", { name: /^Journal$/i }));
    fireEvent.change(await screen.findByLabelText("Tracker API Token"), { target: { value: "ghp_test123" } });
    fireEvent.click(screen.getByRole("button", { name: /Save Tracker Token/i }));

    // Chats list rendered
    fireEvent.click(within(settingsNav).getByRole("button", { name: /^Chats$/i }));
    await screen.findByText(/Project Sessions/i);

    await waitFor(() => {
      expect(calls).toContain("save_router_rules");
      expect(calls).toContain("save_comms_admin_settings");
    });
  });

  it("renders Orchestra subagent sibling tabs and relays permission approval (journal#2975)", async () => {
    const calls: Array<{ cmd: string; args?: Record<string, unknown> }> = [];
    (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      calls.push({ cmd, args });
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, pid: 904 };
        case "pick_project_folder":
          return { root: "/tmp/orch-proj", name: "orch-proj", has_harness: true };
        case "project_sessions":
          return { sessions: [] };
        case "orchestra_subagents":
          return {
            subagents: [
              {
                nick: "worker-1",
                session_id: "sa-1",
                adapter: "agy",
                busy: true,
                pending_permission: { tool: "run_command", summary: "cargo test" },
              },
            ],
          };
        case "orchestra_answer_permission":
          return { ok: true };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project/i })[0]);

    await screen.findByTestId("subagent-tab-worker-1");
    const relay = await screen.findByTestId("subagent-permission-relay");
    fireEvent.click(within(relay).getByRole("button", { name: /Allow once/i }));

    await waitFor(() => {
      expect(
        calls.some(
          (c) => c.cmd === "orchestra_answer_permission" && c.args?.nick === "worker-1" && c.args?.answer === "once"
        )
      ).toBe(true);
      expect(
        calls.some(
          (c) => c.cmd === "spawn_slave_window" && c.args?.nick === "worker-1" && c.args?.sessionId === "sa-1"
        )
      ).toBe(true);
    });
  });

  it("cycles previous and next sent user messages with ArrowUp and ArrowDown in composer", async () => {
    (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, pid: 905 };
        case "chat_send":
          return { ok: true, session_id: "hist-sess-1", mode: "owned" };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);

    const composer = screen.getByLabelText("Message composer") as HTMLTextAreaElement;
    fireEvent.change(composer, { target: { value: "first prompt" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    expect((await screen.findAllByText("first prompt")).length).toBeGreaterThan(0);

    fireEvent.change(composer, { target: { value: "second prompt" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    expect((await screen.findAllByText("second prompt")).length).toBeGreaterThan(0);

    // Type a partial live draft, then press Up -> Up -> Down -> Down
    fireEvent.change(composer, { target: { value: "draft in progress" } });
    composer.setSelectionRange(0, 0);
    fireEvent.keyDown(composer, { key: "ArrowUp" });
    expect(composer.value).toBe("second prompt");

    composer.setSelectionRange(0, 0);
    fireEvent.keyDown(composer, { key: "ArrowUp" });
    expect(composer.value).toBe("first prompt");

    composer.setSelectionRange(composer.value.length, composer.value.length);
    fireEvent.keyDown(composer, { key: "ArrowDown" });
    expect(composer.value).toBe("second prompt");

    composer.setSelectionRange(composer.value.length, composer.value.length);
    fireEvent.keyDown(composer, { key: "ArrowDown" });
    expect(composer.value).toBe("draft in progress");
  });

  it("renders dedicated SlaveWindow in ?slave=1 mode and auto-spawns slave windows from main window (journal#2989)", async () => {
    const calls: Array<{ cmd: string; args?: Record<string, unknown> }> = [];
    (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      calls.push({ cmd, args });
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "project_session_messages":
          return { messages: [{ id: "m1", role: "assistant", content: "Slave worker ready on journal#2989" }] };
        case "chat_attach":
          return { ok: true, mode: "live_elsewhere" };
        case "chat_poll_events":
          return { events: [] };
        case "close_slave_window":
          return { ok: true, closed: true };
        default:
          return null;
      }
    });

    window.history.pushState({}, "", "/?slave=1&nick=worker-a&session=sa-99&root=/tmp/proj&adapter=agy&task=2989");
    render(<App />);
    await screen.findByTestId("slave-window-root");
    expect(screen.getAllByText(/Slave @worker-a/i).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/journal#2989/i).length).toBeGreaterThan(0);
    await screen.findByText(/Slave worker ready on journal#2989/i);

    fireEvent.click(screen.getByRole("button", { name: /Close slave window/i }));
    await waitFor(() => {
      expect(calls.some((c) => c.cmd === "close_slave_window" && c.args?.nick === "worker-a")).toBe(true);
    });
    window.history.pushState({}, "", "/");
  });

  it("toggles Orchestra mode, spawns a slave via SpawnSlaveModal, reads SlaveLogModal, and closes slave (journal#2990)", async () => {
    const calls: Array<{ cmd: string; args?: Record<string, unknown> }> = [];
    (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      calls.push({ cmd, args });
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, pid: 906 };
        case "authorized_models":
          return { connected: true, adapters: [{ adapter: "agy", models: ["gemini-4-neon-medium"] }] };
        case "orchestra_toggle":
          return { ok: true, text: "Orchestration enabled" };
        case "orchestra_spawn_slave":
          return { ok: true, nick: args?.nick };
        case "orchestra_read_slave":
          return { ok: true, log: "Slave @worker-z executed step 1 cleanly." };
        case "orchestra_close_slave":
          return { ok: true };
        case "spawn_slave_window":
          return { ok: true };
        case "close_slave_window":
          return { ok: true };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);

    // Toggle Orchestra mode via /orchestrate slash command (header button removed per journal#3298)
    const composer = await screen.findByLabelText("Message composer");
    fireEvent.change(composer, { target: { value: "/orchestrate" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    await waitFor(() => {
      expect(calls.some((c) => c.cmd === "orchestra_toggle" && c.args?.on === true)).toBe(true);
    });

    // Open SpawnSlaveModal via + Spawn button
    fireEvent.click(await screen.findByTestId("spawn-slave-btn"));
    const modal = await screen.findByTestId("spawn-slave-modal");
    fireEvent.change(within(modal).getByLabelText("Slave nick"), { target: { value: "worker-z" } });
    fireEvent.change(within(modal).getByLabelText("Slave journal task id"), { target: { value: "2990" } });
    fireEvent.click(within(modal).getByRole("button", { name: /^Spawn Slave$/i }));

    await waitFor(() => {
      expect(calls.some((c) => c.cmd === "orchestra_spawn_slave" && c.args?.nick === "worker-z" && c.args?.task === 2990)).toBe(true);
      expect(calls.some((c) => c.cmd === "spawn_slave_window" && c.args?.nick === "worker-z")).toBe(true);
    });

    // Open SlaveLogModal from subagent chip
    await screen.findByTestId("subagent-tab-worker-z");
    fireEvent.click(screen.getByRole("button", { name: /Read log for worker-z/i }));
    await screen.findByText(/Slave @worker-z executed step 1 cleanly/i);

    // Close slave from SlaveLogModal
    fireEvent.click(screen.getByRole("button", { name: /^Close Slave$/i }));
    await waitFor(() => {
      expect(calls.some((c) => c.cmd === "orchestra_close_slave" && c.args?.nick === "worker-z")).toBe(true);
      expect(calls.some((c) => c.cmd === "close_slave_window" && c.args?.nick === "worker-z")).toBe(true);
    });
  });

  it("renders clean chat header toolbar, interactive Edit Mode (hides composer, opens MessageEditorModal), and RAW Mode (journal#3298)", async () => {
    delete (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    render(<App />);

    // Clutter buttons must NOT exist in the chat header toolbar
    expect(screen.queryByTestId("plan-mode-toggle")).toBeNull();
    expect(screen.queryByTestId("orchestra-mode-toggle")).toBeNull();
    expect(screen.queryByRole("button", { name: /Orchestra Rooms/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /Export chat ZIP/i })).toBeNull();
    expect(screen.queryByTestId("prompts-inspector-trigger")).toBeNull();

    // Clean buttons MUST exist
    const editModeBtn = screen.getByTestId("edit-mode-toggle");
    const rawModeBtn = screen.getByTestId("raw-mode-trigger");
    expect(editModeBtn.textContent).toMatch(/Edit Mode/i);
    expect(rawModeBtn.textContent).toMatch(/RAW Mode/i);
    expect(screen.getByTestId("zen-mode-trigger")).toBeTruthy();

    // Create a message in transcript history via /plan so we can edit & inspect it
    const composer = screen.getByLabelText("Message composer") as HTMLTextAreaElement;
    fireEvent.change(composer, { target: { value: "/plan" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    await screen.findByText(/Planning Pipeline enabled/i);

    // Toggle RAW Mode -> shows RAW Mode banner
    fireEvent.click(rawModeBtn);
    await screen.findByTestId("raw-mode-banner");

    // Enter Edit Mode -> hides composer and shows Edit Mode bar
    fireEvent.click(editModeBtn);
    await screen.findByTestId("edit-mode-bar");
    expect(screen.queryByLabelText("Message composer")).toBeNull();

    // Click the message -> opens MessageEditorModal with text tools
    const editableMsg = screen.getByText(/Planning Pipeline enabled/i).closest(".edit-mode-card") as HTMLElement;
    expect(editableMsg).toBeTruthy();
    fireEvent.click(editableMsg);
    const modal = await screen.findByTestId("message-editor-modal");
    const textarea = within(modal).getByTestId("message-editor-textarea") as HTMLTextAreaElement;
    fireEvent.click(within(modal).getByRole("button", { name: /Trim/i }));
    fireEvent.change(textarea, { target: { value: "Edited message text" } });
    fireEvent.click(within(modal).getByTestId("message-editor-save"));

    await screen.findByText("Edited message text");
    expect(screen.queryByTestId("message-editor-modal")).toBeNull();

    // Delete the edited message via modal
    const updatedCard = screen.getByText("Edited message text").closest(".edit-mode-card") as HTMLElement;
    fireEvent.click(updatedCard);
    const modal2 = await screen.findByTestId("message-editor-modal");
    fireEvent.click(within(modal2).getByTestId("message-editor-delete"));
    await waitFor(() => {
      expect(screen.queryByText("Edited message text")).toBeNull();
    });

    // Exit Edit Mode -> composer returns
    fireEvent.click(screen.getByTestId("exit-edit-mode-btn"));
    await screen.findByLabelText("Message composer");
  });

  it("supports unified top-bar Project Knowledge Graph search across journal, mind maps, flowcharts, and Insert #ref", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    const searchCalls: Array<{ query?: string; scope?: string }> = [];

    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
          return {
            root: "/work/demo",
            name: "demo",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: true,
            has_hooks: false,
            has_protocols: false,
          };
        case "inspect_project":
          return {
            root: "/work/demo",
            name: "demo",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: true,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_sessions":
          return {
            connected: true,
            sessions: [
              { id: "s1", title: "Graph Search Chat", adapter: "Antigravity", model: "gemini-4-neon-medium", live: true, running: false, last_ms: 1798000000000, size_bytes: 512 },
            ],
          };
        case "project_session_messages":
          return {
            connected: true,
            messages: [{ id: "m1", role: "user", text: "Hello", time: "10:00" }],
            activity: { running: false, phase: "idle" },
            truncated: false,
          };
        case "project_dashboard_url":
          return { connected: true, url: "http://127.0.0.1:40725/p/demo" };
        case "project_graph_search": {
          searchCalls.push({ query: String(args?.query ?? ""), scope: String(args?.scope ?? "all") });
          return {
            connected: true,
            elapsed_ms: 8,
            query: String(args?.query ?? ""),
            scope: String(args?.scope ?? "all"),
            counts: { graph: 1, journal: 1, mindmaps: 1, flowcharts: 1 },
            journal: [
              {
                id: 3322,
                category: "specification",
                title: "Ultimatool Top Search Bar — Unified Graph Search",
                snippet: "Search across project graph, journal, mind maps, and flowcharts",
                body: "Specification for CON-248 unified top-bar graph search referencing journal#2873.",
                flags: ["specification", "verified"],
                tags: ["ultimatool", "search"],
                open: false,
                created: "2027-01-02T00:00:00Z",
                links_count: 1,
                linked: [{ id: 2873, title: "CON-248", via: "cites" }],
              },
            ],
            mindmaps: [
              {
                id: 378,
                kind: "mindmap",
                title: "Ultimatool Unified Project Graph Search",
                closed: false,
                root: 2666,
                nodes_count: 5,
                matched_node_id: 2668,
                matched_snippet: "Nano Banana split-pane overlay",
                refs: [3322],
                nodes: [
                  { id: 2666, kind: "topic", text: "Graph Search", state: "open", parent: null, refs: [] },
                  { id: 2668, kind: "decision", text: "Split-pane UI", state: "done", parent: 2666, refs: [3322] },
                ],
                edges: [],
              },
            ],
            flowcharts: [
              {
                id: 379,
                kind: "flowchart",
                title: "Ultimatool Unified Graph Search Plan Chain",
                direction: "right",
                closed: false,
                root: 2667,
                nodes_count: 4,
                matched_node_id: 2673,
                matched_snippet: "Backend project_graph_search IPC",
                refs: [3323, 3324],
                nodes: [
                  { id: 2672, kind: "start", text: "Start", state: "done", parent: 2667, refs: [] },
                  { id: 2673, kind: "process", text: "Backend IPC", state: "done", parent: 2667, refs: [3323] },
                ],
                edges: [{ from: 2672, to: 2673, label: "" }],
              },
            ],
            graph_nodes: [
              {
                id: 2668,
                map_id: 378,
                map_kind: "mindmap",
                map_title: "Ultimatool Unified Project Graph Search",
                kind: "decision",
                state: "open",
                text: "Split-pane UI",
                refs: [3322],
              },
            ],
          };
        }
        case "authorized_models":
          return { connected: true, adapters: [{ adapter: "agy", models: ["gemini-4-neon-medium"] }] };
        case "chat_attach":
          return { ok: true, mode: "shared", attached: false, session_id: "s1" };
        case "chat_poll_events":
          return { last_seq: 0, events: [] };
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);
    await screen.findAllByText("demo");

    // Open top-bar unified search
    fireEvent.click(screen.getByRole("button", { name: /open command palette/i }));
    const dialog = await screen.findByRole("dialog", { name: /command palette/i });
    const searchInput = within(dialog).getByLabelText(/search commands, chats, maps, settings/i);
    fireEvent.change(searchInput, { target: { value: "CON-248" } });

    // Wait for grouped results from Journal, Mind Maps, Flowcharts, and Graph Nodes
    await within(dialog).findAllByText(/Ultimatool Top Search Bar — Unified Graph Search/i);
    expect(within(dialog).getByText("JOURNAL")).toBeInTheDocument();
    expect(within(dialog).getByText("MIND MAPS")).toBeInTheDocument();
    expect(within(dialog).getByText("FLOWCHARTS")).toBeInTheDocument();
    expect(within(dialog).getByText("GRAPH NODES")).toBeInTheDocument();
    expect(within(dialog).getByRole("img", { name: /Journal #3322 graph preview/i })).toBeInTheDocument();

    // Filter to Mind Maps scope and verify Mind Map SVG preview + Insert #ref
    fireEvent.click(within(dialog).getByRole("tab", { name: /Mind Maps/i }));
    await within(dialog).findByRole("img", { name: /Mind map #378 preview/i });

    // Insert #378 into the chat composer
    fireEvent.click(within(dialog).getByRole("button", { name: /Insert #378/i }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: /command palette/i })).toBeNull();
    });
    const composer = screen.getByLabelText("Message composer") as HTMLTextAreaElement;
    expect(composer.value).toContain("map#378");
    expect(searchCalls.length).toBeGreaterThanOrEqual(1);
  });

  it("supports Research Pipeline mode (/research, PipelineModeStrip 3-stage stepper, and 3-choice ResearchExitCard, CON-256)", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    const answers: string[] = [];
    let pollCount = 0;
    let attachedTab = 1;

    invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case "default_data_dir":
          return "/home/dev/.local/share/harness-multitool";
        case "daemon_status":
          return { connected: true, address: "127.0.0.1:40725" };
        case "pick_project_folder":
        case "inspect_project":
          return {
            root: "/work/demo",
            name: "demo",
            exists: true,
            has_harness: true,
            has_journal: true,
            has_maps: true,
            has_hooks: false,
            has_protocols: false,
          };
        case "project_sessions":
          return {
            connected: true,
            sessions: [
              { id: "s-res", title: "Research Chat", adapter: "Antigravity", model: "gemini-4-neon-medium", live: true, running: false, last_ms: 1798000000000, size_bytes: 512 },
            ],
          };
        case "project_session_messages":
          return {
            session_id: "s-res",
            messages: [{ id: "m1", role: "assistant", content: "Research API limits", at_ms: Date.now() }],
            activity: { running: false, phase: "idle" },
            truncated: false,
          };
        case "authorized_models":
          return { connected: true, adapters: [{ adapter: "agy", models: ["gemini-4-neon-medium"] }] };
        case "chat_attach":
          attachedTab = Number(args?.tabId ?? 1);
          return { ok: true, mode: "shared", attached: true, session_id: "s-res", tab_id: attachedTab };
        case "session_control_op":
          return { ok: true };
        case "chat_answer":
          answers.push(String(args?.answer ?? ""));
          return { ok: true };
        case "chat_poll_events": {
          pollCount += 1;
          if (pollCount === 1) {
            return {
              last_seq: 2,
              events: [
                { seq: 1, event: { kind: "research_mode", tab: attachedTab, on: true, by: "agent" } },
                {
                  seq: 2,
                  event: {
                    kind: "ask",
                    tab: attachedTab,
                    call: {
                      id: "research-ask-1",
                      name: "mode__research_exit",
                      input: { summary: "Rate limit is 100 req/min; sandbox available." },
                    },
                  },
                },
              ],
            };
          }
          return { last_seq: 2, events: [] };
        }
        default:
          return null;
      }
    });

    render(<App />);
    await screen.findByText(/^Connected$/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);
    await screen.findAllByText("demo");
    const resBtn = await screen.findAllByRole("button", { name: /Research Chat/i });
    fireEvent.click(resBtn[0]);
    await screen.findByText("Research API limits");

    // Trigger /research slash command -> activates Research Pipeline and renders PipelineModeStrip
    const composer = screen.getByLabelText("Message composer") as HTMLTextAreaElement;
    fireEvent.change(composer, { target: { value: "/research" } });
    fireEvent.keyDown(composer, { key: "Enter" });

    const strip = await screen.findByTestId("pipeline-mode-strip");
    expect(strip).toHaveAttribute("data-mode", "research");
    expect(within(strip).getByText("RESEARCH PIPELINE")).toBeInTheDocument();
    expect(within(strip).getByText("1. Research")).toBeInTheDocument();
    expect(within(strip).getByText("2. Plan")).toBeInTheDocument();
    expect(within(strip).getByText("3. Debug")).toBeInTheDocument();

    // Wait for ResearchExitCard from polled research_exit ask
    const card = await screen.findByTestId("research-exit-card");
    expect(within(card).getByText(/Rate limit is 100 req\/min/i)).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: /Finish Research Only/i })).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: /Keep Researching/i })).toBeInTheDocument();

    // Click "Approve & Start Planning" -> sends chat_answer("always")
    fireEvent.click(within(card).getByRole("button", { name: /Approve & Start Planning/i }));
    await waitFor(() => {
      expect(answers).toContain("always");
    });
  });
});
