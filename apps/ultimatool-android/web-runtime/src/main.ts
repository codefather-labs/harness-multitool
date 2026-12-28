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
  const host = typeof window !== "undefined" ? (window.UltimatoolAndroid ?? window.LinuxBoxAndroid) : undefined;
  const term = new Terminal({
    cursorBlink: true,
    cursorStyle: "block",
    fontFamily: "ui-monospace, 'JetBrains Mono', Menlo, Consolas, monospace",
    fontSize: 13,
    lineHeight: 1.25,
    linkHandler: {
      activate(_ev, uri) {
        host?.onTerminalUrl?.(uri);
      }
    },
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

  const decoder = new TextDecoder();
  let recentOutput = "";
  let toolkitNotified = false;
  let multitoolNotified = false;
  let compilersNotified = false;
  let guiNotified = false;
  let autoFollow = true;

  const trimUrlTrailing = (raw: string): string => raw.replace(/[.,;:!?)'"\]]+$/, "");
  const URL_RE = /https?:\/\/[^\s<>"'`\x1b]+/g;
  const URL_CONT_RE = /^[A-Za-z0-9\-._~:/?#[\]@!$&'()*+,;=%]+$/;

  // Reconstruct a full URL spanning either soft-wrapped rows (isWrapped) or TUI hard-wrapped
  // continuation rows (e.g. `agy login --no-browser` printing long OAuth URLs across lines).
  const findUrlsForRow = (
    rowIndex: number
  ): Array<{
    url: string;
    startRow: number;
    startCol: number;
    endRow: number;
    endCol: number;
  }> => {
    const buf = term.buffer.active;
    if (rowIndex < 0 || rowIndex >= buf.length) return [];

    // Walk up while current row is soft-wrapped OR looks like a pure URL continuation of the line above.
    let startRow = rowIndex;
    while (startRow > 0) {
      const curLine = buf.getLine(startRow);
      if (!curLine) break;
      if (curLine.isWrapped) {
        startRow--;
        continue;
      }
      const curTrimmed = curLine.translateToString(true).trim();
      const prevText = buf.getLine(startRow - 1)?.translateToString(true) ?? "";
      if (
        curTrimmed.length > 0 &&
        URL_CONT_RE.test(curTrimmed) &&
        !curTrimmed.startsWith("http://") &&
        !curTrimmed.startsWith("https://") &&
        (prevText.includes("http://") || prevText.includes("https://") || URL_CONT_RE.test(prevText.trim()))
      ) {
        startRow--;
        continue;
      }
      break;
    }

    // Walk down while next row is soft-wrapped OR is a pure URL continuation of our URL.
    let endRow = rowIndex;
    while (endRow + 1 < buf.length) {
      const nextLine = buf.getLine(endRow + 1);
      if (!nextLine) break;
      if (nextLine.isWrapped) {
        endRow++;
        continue;
      }
      const nextTrimmed = nextLine.translateToString(true).trim();
      const curText = buf.getLine(endRow)?.translateToString(true) ?? "";
      if (
        nextTrimmed.length > 0 &&
        URL_CONT_RE.test(nextTrimmed) &&
        !nextTrimmed.startsWith("http://") &&
        !nextTrimmed.startsWith("https://") &&
        (curText.includes("http://") || curText.includes("https://") || URL_CONT_RE.test(curText.trim()))
      ) {
        endRow++;
        continue;
      }
      break;
    }

    // Build concatenated text and track exact (row, col) for each character.
    let combined = "";
    const charCoords: Array<{ row: number; col: number }> = [];
    for (let r = startRow; r <= endRow; r++) {
      const line = buf.getLine(r);
      if (!line) continue;
      const raw = line.translateToString(r === endRow || !buf.getLine(r + 1)?.isWrapped);
      const isHardContinuation = r > startRow && !line.isWrapped;
      const sliceStart = isHardContinuation ? raw.search(/\S/) : 0;
      const startIdx = sliceStart < 0 ? raw.length : sliceStart;
      for (let i = startIdx; i < raw.length; i++) {
        combined += raw[i];
        charCoords.push({ row: r, col: i });
      }
    }

    const found: Array<{
      url: string;
      startRow: number;
      startCol: number;
      endRow: number;
      endCol: number;
    }> = [];
    URL_RE.lastIndex = 0;
    let m: RegExpExecArray | null;
    while ((m = URL_RE.exec(combined)) !== null) {
      const cleaned = trimUrlTrailing(m[0]);
      if (cleaned.length < 10) continue;
      const startCoord = charCoords[m.index];
      const endCoord = charCoords[m.index + cleaned.length - 1];
      if (!startCoord || !endCoord) continue;
      found.push({
        url: cleaned,
        startRow: startCoord.row,
        startCol: startCoord.col,
        endRow: endCoord.row,
        endCol: endCoord.col
      });
    }
    return found;
  };

  // Register interactive link provider: URLs are underlined by xterm without mutating PTY bytes,
  // and tapping one shows the "Copy / Open in Chrome" action bar for that exact full URL.
  term.registerLinkProvider({
    provideLinks(bufferLineNumber, callback) {
      const found = findUrlsForRow(bufferLineNumber - 1);
      if (found.length === 0) {
        callback(undefined);
        return;
      }
      const links = found.map((item) => ({
        range: {
          start: { x: item.startCol + 1, y: item.startRow + 1 },
          end: { x: item.endCol + 1, y: item.endRow + 1 }
        },
        text: item.url,
        decorations: { pointerCursor: true, underline: true },
        activate: (_ev: MouseEvent, uri: string) => {
          host?.onTerminalUrl?.(uri);
        }
      }));
      callback(links);
    }
  });

  // Touch-friendly single-tap URL detection on mobile WebView (where xterm hover+click can miss).
  container.addEventListener("click", (ev) => {
    const rect = container.getBoundingClientRect();
    if (rect.height <= 0 || term.rows <= 0) return;
    const relY = ev.clientY - rect.top;
    const viewportRow = Math.floor((relY / rect.height) * term.rows);
    const bufferRow = term.buffer.active.viewportY + Math.max(0, Math.min(term.rows - 1, viewportRow));
    const found = findUrlsForRow(bufferRow);
    if (found.length > 0) {
      host?.onTerminalUrl?.(found[0].url);
    }
  });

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
      recentOutput = (recentOutput + text).slice(-4096);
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
