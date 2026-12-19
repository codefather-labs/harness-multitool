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

  it("shows clean empty states on Project Dashboard, Knowledge Graph, and Settings when no project is open", () => {
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: /^Project Dashboard$/i }));
    expect(screen.getByText(/No Project Open/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /^Knowledge Graph$/i }));
    expect(screen.getByText(/Open a project with a/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));
    fireEvent.click(screen.getByRole("button", { name: /^Message Hooks$/i }));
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
    await screen.findByText(/Daemon connected/i);
    fireEvent.click(screen.getAllByRole("button", { name: /^Open Project$/i })[0]);

    expect(await screen.findByText(/Opened sample-project/i)).toBeInTheDocument();
    expect(await screen.findByText(/billing-dev · Refactor billing service/i)).toBeInTheDocument();
    expect(await screen.findByText(/Please audit the Stripe webhook handler/i)).toBeInTheDocument();
    expect(await screen.findByText(/Audited webhook signature verification/i)).toBeInTheDocument();
  });
});
