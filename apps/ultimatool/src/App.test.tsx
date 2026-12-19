import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import App from "./App";

describe("Harness Ultimatool — Zero-Mock Classic LLM Desktop (CON-246)", () => {
  beforeEach(() => {
    localStorage.clear();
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
});
