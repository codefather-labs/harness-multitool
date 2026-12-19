import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import App from "./App";

describe("Harness Ultimatool U2 — Theme System, Startup & Multi-Tab Workspace", () => {
  it("switches smoothly between dark, light, and system themes", () => {
    render(<App />);
    const btn = screen.getByRole("button", { name: /switch theme/i });
    expect(document.documentElement.dataset.theme).toBe("dark");
    fireEvent.click(btn);
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(btn).toHaveTextContent(/light/i);
    fireEvent.click(btn);
    expect(btn).toHaveTextContent(/system/i);
  });

  it("navigates from Startup Home to Multi-Tab Workspace, renders HOOK/CALLBACK/PROTOCOL cards, and submits prompts", () => {
    render(<App />);
    expect(screen.getByText(/Your Constellation of Autonomous Agents/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /open workspace/i }));
    expect(screen.getByTestId("hook-card")).toHaveTextContent(/captain-greeting \[session\]/i);
    expect(screen.getByTestId("callback-card")).toHaveTextContent(/con243-u1/i);
    expect(screen.getByTestId("protocol-card")).toHaveTextContent(/reverse-engineering/i);

    // Approve protocol updates badge to BOUND
    fireEvent.click(screen.getByRole("button", { name: /approve protocol/i }));
    expect(screen.getByTestId("protocol-card")).toHaveTextContent(/BOUND/i);

    // Switch to second tab
    fireEvent.click(screen.getByText(/skyrim-builder/i));
    expect(screen.getByText(/Check mesh failover status/i)).toBeInTheDocument();

    // Send a new prompt
    const input = screen.getByLabelText(/message composer/i);
    fireEvent.change(input, { target: { value: "Run failover check now" } });
    fireEvent.submit(input.closest("form")!);
    expect(screen.getByText("Run failover check now")).toBeInTheDocument();
  });

  it("renders Built-In Native Project Dashboard Kanban, filters tickets, and navigates to Interactive Knowledge Graph", () => {
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: /native project dashboard/i }));
    expect(screen.getByRole("heading", { name: /Native Project Dashboard/i })).toBeInTheDocument();
    expect(screen.getByText(/CON-242: Behavioral Protocol Message Hooks/i)).toBeInTheDocument();

    // Toggle Public Tunnel
    const tunnelBtn = screen.getByRole("button", { name: /public tunnel: off/i });
    fireEvent.click(tunnelBtn);
    expect(screen.getByRole("button", { name: /public tunnel: live/i })).toBeInTheDocument();

    // Filter tickets
    const filter = screen.getByLabelText(/filter dashboard tickets/i);
    fireEvent.change(filter, { target: { value: "2757" } });
    expect(screen.getByText(/CON-241: Self-Healing Master-Slave Failover Mesh/i)).toBeInTheDocument();

    // Open Full Graph and switch Flowchart -> Mind Map -> inspect detail drawer
    fireEvent.click(screen.getByRole("button", { name: /open full graph/i }));
    expect(screen.getByLabelText(/flowchart canvas/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /^mind map$/i }));
    expect(screen.getByLabelText(/mind map canvas/i)).toBeInTheDocument();
    expect(screen.getByTestId("graph-detail-drawer")).toBeInTheDocument();
  });

  it("renders all 16 Settings sections, manages Message Hooks CRUD, opens Overlays, and displays all 8 InboundKind notifications", () => {
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: /settings control center/i }));
    expect(screen.getByText(/Settings \(16\)/i)).toBeInTheDocument();

    // Switch to Telegram Failover Mesh & Theme sections
    fireEvent.click(screen.getByRole("button", { name: /^Telegram$/i }));
    expect(screen.getByText(/Master-Slave Failover Mesh/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /^Theme$/i }));
    fireEvent.click(screen.getByRole("button", { name: /Light \(Daylight Alabaster\)/i }));
    expect(document.documentElement.dataset.theme).toBe("light");

    // Create and delete a Message Hook
    fireEvent.change(screen.getByLabelText(/new hook name/i), { target: { value: "pirate-mode" } });
    fireEvent.change(screen.getByLabelText(/new hook instruction/i), { target: { value: "Speak like a captain." } });
    fireEvent.click(screen.getByRole("button", { name: /add hook/i }));
    expect(screen.getByText("pirate-mode")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /delete hook pirate-mode/i }));
    expect(screen.queryByText("pirate-mode")).not.toBeInTheDocument();

    // Trigger Permission, Leave, Chat Editor, and Orchestra Room overlays
    fireEvent.click(screen.getByRole("button", { name: /preview permission/i }));
    expect(screen.getByTestId("overlay-permission")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /allow once/i }));

    fireEvent.click(screen.getByRole("button", { name: /preview leave/i }));
    expect(screen.getByTestId("overlay-leave")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /^leave$/i }));

    fireEvent.click(screen.getByRole("button", { name: /chat editor/i }));
    expect(screen.getByTestId("overlay-chat-edit")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /save copy/i }));

    fireEvent.click(screen.getByRole("button", { name: /orchestra room/i }));
    expect(screen.getByTestId("overlay-room")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /close overlay/i }));

    // Trigger all 8 InboundKind notification toasts
    fireEvent.click(screen.getByRole("button", { name: /preview all 8 toasts/i }));
    for (const kind of ["telegram", "voice", "agent", "callback", "hook", "protocol", "reminder", "game"]) {
      expect(screen.getByTestId(`toast-${kind}`)).toBeInTheDocument();
    }
  });

  it("renders CON-244 Verifier Gate card, sibling Verifier tab badge, Dashboard strip, and Flowchart gate node in Dark & Light themes", () => {
    localStorage.clear();
    render(<App />);
    // Workspace: Verifier Gate card + sibling Verifier tab badge
    fireEvent.click(screen.getByRole("button", { name: /open workspace/i }));
    expect(screen.getByTestId("verifier-gate-card")).toHaveTextContent(/VERIFY GATE · R1/i);
    expect(screen.getByTestId("verifier-gate-card")).toHaveTextContent(/verifier-f314/i);
    expect(screen.getByTestId("verifier-tab-badge")).toHaveTextContent(/VERIFIER/i);

    // Switch to Light theme and verify Verifier Gate remains rendered
    fireEvent.click(screen.getByRole("button", { name: /switch theme/i }));
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(screen.getByTestId("verifier-gate-card")).toBeInTheDocument();

    // Native Project Dashboard: Verifier Gate strip
    fireEvent.click(screen.getByRole("button", { name: /native project dashboard/i }));
    expect(screen.getByTestId("dashboard-verifier-strip")).toHaveTextContent(/Verifier Gate · Flowchart #314/i);

    // Knowledge Graph: terminal Verifier Gate node
    fireEvent.click(screen.getByRole("button", { name: /open full graph/i }));
    expect(screen.getByText(/Verifier Gate · CON-244/i)).toBeInTheDocument();
  });
});
