import "@xterm/xterm/css/xterm.css";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { checkSupport, createKernel, domCodeToLinux, MemoryFs } from "unkernel";
import kernelWasmUrl from "unkernel/unkernel.wasm?url";
import { createAndroidNetBackend } from "./androidNet";
import {
  attachWindowBridge,
  notifyAndroidState,
  notifyAndroidSupport
} from "./bridge";
import { COMPILERS_DONE_MARKER } from "./compilersSuite";
import { DesktopRuntime } from "./desktopRuntime";
import { TOOLKIT_DONE_MARKER } from "./devToolkit";
import { FbCanvasController } from "./fbCanvasController";
import { GUI_READY_MARKER } from "./guiDesktop";
import { MULTITOOL_DONE_MARKER } from "./multitoolInstaller";
import { UnkernelController, type UnkernelSdk } from "./unkernelController";

import { RUNTIME_VERSION, describeRuntime } from "./version";

export { RUNTIME_VERSION, describeRuntime };

function createRealSdk(): UnkernelSdk {
  return {
    checkSupport: () => checkSupport(),
    createMemoryFs: () => new MemoryFs(),
    createKernel: (opts) => createKernel(opts as Parameters<typeof createKernel>[0])
  };
}

export async function mountTerminalApp(container: HTMLElement): Promise<UnkernelController> {
  const term = new Terminal({
    cursorBlink: true,
    cursorStyle: "block",
    fontFamily: "ui-monospace, 'JetBrains Mono', Menlo, Consolas, monospace",
    fontSize: 13,
    lineHeight: 1.25,
    theme: {
      background: "#0b0d12",
      foreground: "#e2e8f0",
      cursor: "#818cf8",
      cursorAccent: "#0b0d12",
      selectionBackground: "#312e81",
      black: "#0f172a",
      red: "#f87171",
      green: "#34d399",
      yellow: "#fbbf24",
      blue: "#60a5fa",
      magenta: "#c084fc",
      cyan: "#38bdf8",
      white: "#e2e8f0",
      brightBlack: "#64748b",
      brightGreen: "#6ee7b7",
      brightYellow: "#fcd34d",
      brightCyan: "#7dd3fc",
      brightWhite: "#f8fafc"
    }
  });

  const fitAddon = new FitAddon();
  term.loadAddon(fitAddon);
  term.open(container);
  fitAddon.fit();

  const host = typeof window !== "undefined" ? (window.UltimatoolAndroid ?? window.LinuxBoxAndroid) : undefined;
  const decoder = new TextDecoder();
  let recentOutput = "";
  let toolkitNotified = false;
  let multitoolNotified = false;
  let compilersNotified = false;
  let guiNotified = false;
  let autoFollow = true;

  const isNearBottom = (): boolean => {
    const buf = term.buffer.active;
    return buf.baseY - buf.viewportY <= 2;
  };

  term.onScroll(() => {
    autoFollow = isNearBottom();
  });

  const params = new URLSearchParams(window.location.search);
  const netBase = params.get("netBase") ?? undefined;
  const netFactory = netBase ? () => createAndroidNetBackend(netBase) : undefined;

  const controller = new UnkernelController(createRealSdk(), {
    onStateChange(state, detail) {
      notifyAndroidState(host, state, detail);
      if (state === "booting") {
        toolkitNotified = false;
        multitoolNotified = false;
        compilersNotified = false;
        guiNotified = false;
        recentOutput = "";
        autoFollow = true;
        term.clear();
        term.writeln(`\x1b[38;2;165;180;252m● LinuxBox\x1b[0m  Booting ${detail || "Linux 7.x"}...`);
        term.scrollToBottom();
      } else if (state === "error" && detail) {
        term.writeln(`\r\n\x1b[31m[LinuxBox Error]\x1b[0m ${detail}`);
        term.scrollToBottom();
      }
    },
    onSupportReport(report) {
      notifyAndroidSupport(host, report);
    },
    onOutput(bytes) {
      const text = decoder.decode(bytes, { stream: true });
      const shouldScroll = autoFollow || isNearBottom();
      term.write(text, () => {
        if (shouldScroll) {
          term.scrollToBottom();
        }
      });
      recentOutput = (recentOutput + text).slice(-2048);
      if (!toolkitNotified && recentOutput.includes(`\n${TOOLKIT_DONE_MARKER}`)) {
        toolkitNotified = true;
        host?.onToolkitInstalled?.("Dev Toolkit installed and verified (python3, curl, wget, git)");
      }
      if (!multitoolNotified && recentOutput.includes(`\n${MULTITOOL_DONE_MARKER}`)) {
        multitoolNotified = true;
        host?.onMultitoolInstalled?.("Harness Multitool installed and verified");
      }
      if (!compilersNotified && recentOutput.includes(`\n${COMPILERS_DONE_MARKER}`)) {
        compilersNotified = true;
        host?.onCompilersVerified?.(
          "Verified C/C++ (OpenSSL+SQLite3+zlib), Go, Rust, CMake, ripgrep, tmux, sqlite3, jq, git, python3"
        );
      }
      const guiMatch = recentOutput.match(new RegExp(`\\n${GUI_READY_MARKER}:(openbox|xfce)`));
      if (!guiNotified && guiMatch) {
        guiNotified = true;
        host?.onGuiSessionStarted?.(guiMatch[1]);
      }
    }
  });

  const displayViewEl = document.getElementById("display-view");
  const canvasEl = document.getElementById("fb-canvas") as HTMLCanvasElement | null;
  const placeholderEl = document.getElementById("display-placeholder");
  const ctx = canvasEl?.getContext("2d") ?? null;

  const fbCanvas = new FbCanvasController(
    {
      getFrame: () => controller.getKernel()?.frame?.() ?? null,
      getEvdev: () => controller.getKernel()?.evdev,
      onViewModeChanged(mode) {
        if (displayViewEl) {
          displayViewEl.style.display = mode === "display" ? "flex" : "none";
        }
        container.style.display = mode === "display" ? "none" : "block";
        if (mode === "terminal") {
          requestAnimationFrame(syncSize);
        }
      },
      onDisplayActiveChanged(active, width, height) {
        if (placeholderEl) {
          placeholderEl.style.display = active ? "none" : "block";
        }
        host?.onDisplayActive?.(active, width, height);
      }
    },
    (frame) => {
      if (!canvasEl || !ctx) return;
      if (canvasEl.width !== frame.width || canvasEl.height !== frame.height) {
        canvasEl.width = frame.width;
        canvasEl.height = frame.height;
      }
      ctx.putImageData(new ImageData(new Uint8ClampedArray(frame.data), frame.width, frame.height), 0, 0);
    }
  );

  if (canvasEl) {
    let pointerDown = false;
    canvasEl.addEventListener("pointerdown", (e) => {
      pointerDown = true;
      canvasEl.setPointerCapture?.(e.pointerId);
      fbCanvas.handlePointer("down", e.clientX, e.clientY, canvasEl.getBoundingClientRect());
    });
    canvasEl.addEventListener("pointermove", (e) => {
      if (!pointerDown && e.pointerType === "touch") return;
      fbCanvas.handlePointer("move", e.clientX, e.clientY, canvasEl.getBoundingClientRect());
    });
    canvasEl.addEventListener("pointerup", (e) => {
      pointerDown = false;
      fbCanvas.handlePointer("up", e.clientX, e.clientY, canvasEl.getBoundingClientRect());
    });
  }

  window.addEventListener("keydown", (e) => {
    if (fbCanvas.getViewMode() !== "display") return;
    const code = domCodeToLinux(e.code);
    if (code && fbCanvas.handleKey(code, true)) {
      e.preventDefault();
    }
  });
  window.addEventListener("keyup", (e) => {
    if (fbCanvas.getViewMode() !== "display") return;
    const code = domCodeToLinux(e.code);
    if (code && fbCanvas.handleKey(code, false)) {
      e.preventDefault();
    }
  });

  const desktop = new DesktopRuntime(controller, "Linux 7.3 (unkernel)");
  const api = attachWindowBridge(controller, kernelWasmUrl, desktop, host, netFactory, fbCanvas);

  term.onData((data) => {
    autoFollow = true;
    term.scrollToBottom();
    if (controller.getState() === "running") {
      controller.sendInput(data);
    }
  });

  const syncSize = () => {
    try {
      fitAddon.fit();
      if (term.cols > 0 && term.rows > 0) {
        controller.resize(term.cols, term.rows);
      }
      if (autoFollow) {
        term.scrollToBottom();
      }
    } catch {
      // ignore transient layout errors before first paint
    }
  };
  window.addEventListener("resize", syncSize);
  window.visualViewport?.addEventListener("resize", syncSize);
  if (typeof ResizeObserver !== "undefined") {
    const ro = new ResizeObserver(() => syncSize());
    ro.observe(container);
  }
  requestAnimationFrame(syncSize);

  const distroUrl = params.get("distro") ?? undefined;
  const distroName = params.get("distroName") ?? undefined;
  if (params.get("autoboot") !== "0") {
    try {
      await controller.boot({
        distroUrl,
        distroName,
        kernelUrl: kernelWasmUrl,
        cols: term.cols || 80,
        rows: term.rows || 24,
        display: { width: 800, height: 600 },
        net: netFactory?.()
      });
      void api.requestTelemetry();
      void api.requestDirectory("/");
    } catch (err) {
      host?.onRuntimeLog(`Boot failed: ${err instanceof Error ? err.message : String(err)}`);
    }
  }

  return controller;
}

if (typeof document !== "undefined") {
  const root = document.getElementById("terminal");
  if (root) {
    void mountTerminalApp(root);
  }
}
