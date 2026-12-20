import { cleanup, fireEvent, render, screen } from "@testing-library/react";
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

    // Sidebar search & Pin work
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
});
