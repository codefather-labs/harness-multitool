import {
  buildCompilersSuiteCommand,
  buildCompilersSuiteScript,
  COMPILERS_SCRIPT_NAME
} from "./compilersSuite";
import type { DesktopRuntime } from "./desktopRuntime";
import { buildToolkitInstallCommand } from "./devToolkit";
import type { FbCanvasController, MouseButtonMode, ViewMode } from "./fbCanvasController";
import {
  buildDesktopInstallCommand,
  buildDesktopLaunchCommand,
  buildDesktopStopCommand,
  type DesktopEnvironment
} from "./guiDesktop";
import { buildMultitoolInstallCommand } from "./multitoolInstaller";
import {
  bytesToBase64,
  type ControllerState,
  type SupportReportLike,
  type UnkernelController
} from "./unkernelController";

export interface AndroidBridgeHost {
  onStateChanged(state: string, detail: string): void;
  onSupportReport(reportJson: string): void;
  onRuntimeLog(message: string): void;
  onDesktopTelemetry?(telemetryJson: string): void;
  onDirectoryListing?(listingJson: string): void;
  onFileContent?(payloadJson: string): void;
  onToolkitInstalled?(summary: string): void;
  onMultitoolInstalled?(summary: string): void;
  onCompilersVerified?(summary: string): void;
  onGuiSessionStarted?(env: string): void;
  onDisplayActive?(active: boolean, width: number, height: number): void;
  onExecResult?(resultJson: string): void;
  onTerminalUrl?(url: string): void;
  onOpenUrl?(url: string): void;
}

export interface LinuxBoxWindowApi {
  sendInput(data: string): void;
  resize(cols: number, rows: number): void;
  boot(distroUrl?: string, distroName?: string): Promise<void>;
  reset(distroUrl?: string, distroName?: string): Promise<void>;
  importFile(name: string, base64Data: string): string;
  exportFile(name: string): string;
  listSharedFiles(): string;
  requestTelemetry(): Promise<void>;
  requestDirectory(path: string): Promise<void>;
  requestReadFile(path: string): Promise<void>;
  installDevTools(mode?: "alpine" | "debian" | "auto"): void;
  installMultitool(): void;
  installCompilersSuite(mode?: "alpine" | "debian" | "auto"): void;
  installDesktop(env: DesktopEnvironment): void;
  launchDesktop(env: DesktopEnvironment): void;
  stopDesktop(): void;
  setViewMode(mode: ViewMode): void;
  setMouseButton(button: MouseButtonMode): void;
  exec(reqId: string, command: string, timeoutMs?: number): Promise<void>;
  sync(): Promise<void>;
  getState(): ControllerState;
}

declare global {
  interface Window {
    LinuxBoxAndroid?: AndroidBridgeHost;
    UltimatoolAndroid?: AndroidBridgeHost;
    linuxbox?: LinuxBoxWindowApi;
    ultimatoolLinux?: LinuxBoxWindowApi;
  }
}

export function serializeBridgePayload(payload: unknown): string {
  return JSON.stringify(payload);
}

export function notifyAndroidState(
  host: AndroidBridgeHost | undefined,
  state: ControllerState,
  detail?: string
): void {
  host?.onStateChanged(state, detail ?? "");
}

export function notifyAndroidSupport(
  host: AndroidBridgeHost | undefined,
  report: SupportReportLike
): void {
  host?.onSupportReport(serializeBridgePayload(report));
}

export function attachWindowBridge(
  controller: UnkernelController,
  defaultKernelUrl?: string,
  desktop?: DesktopRuntime,
  host?: AndroidBridgeHost,
  netBackendFactory?: () => unknown,
  fbCanvas?: FbCanvasController
): LinuxBoxWindowApi {
  const api: LinuxBoxWindowApi = {
    sendInput(data: string) {
      controller.sendInput(data);
    },
    resize(cols: number, rows: number) {
      controller.resize(cols, rows);
    },
    async boot(distroUrl?: string, distroName?: string) {
      await controller.boot({
        distroUrl,
        distroName,
        kernelUrl: defaultKernelUrl,
        display: { width: 800, height: 600 },
        net: netBackendFactory?.()
      });
    },
    async reset(distroUrl?: string, distroName?: string) {
      await controller.reset({
        distroUrl,
        distroName,
        kernelUrl: defaultKernelUrl,
        display: { width: 800, height: 600 },
        net: netBackendFactory?.()
      });
    },
    importFile(name: string, base64Data: string) {
      return controller.importHostFile(name, base64Data);
    },
    exportFile(name: string) {
      return controller.exportHostFile(name);
    },
    listSharedFiles() {
      return serializeBridgePayload(controller.listSharedFiles());
    },
    async requestTelemetry() {
      if (!desktop) return;
      try {
        const snap = await desktop.collectTelemetry();
        host?.onDesktopTelemetry?.(serializeBridgePayload(snap));
      } catch (err) {
        host?.onRuntimeLog(`Telemetry failed: ${err instanceof Error ? err.message : String(err)}`);
      }
    },
    async requestDirectory(path: string) {
      if (!desktop) return;
      try {
        const entries = await desktop.listDirectory(path);
        host?.onDirectoryListing?.(serializeBridgePayload({ path, entries }));
      } catch (err) {
        host?.onRuntimeLog(`listDir failed: ${err instanceof Error ? err.message : String(err)}`);
      }
    },
    async requestReadFile(path: string) {
      if (!desktop) return;
      try {
        const content = await desktop.readGuestFile(path);
        host?.onFileContent?.(serializeBridgePayload({ path, content }));
      } catch (err) {
        host?.onRuntimeLog(`readFile failed: ${err instanceof Error ? err.message : String(err)}`);
      }
    },
    installDevTools(mode: "alpine" | "debian" | "auto" = "auto") {
      controller.sendInput(buildToolkitInstallCommand(mode));
    },
    installMultitool() {
      controller.sendInput(buildMultitoolInstallCommand());
    },
    installCompilersSuite(mode: "alpine" | "debian" | "auto" = "auto") {
      const script = buildCompilersSuiteScript(mode);
      const b64 = bytesToBase64(new TextEncoder().encode(script));
      controller.importHostFile(COMPILERS_SCRIPT_NAME, b64);
      controller.sendInput(buildCompilersSuiteCommand());
    },
    installDesktop(env: DesktopEnvironment) {
      controller.sendInput(buildDesktopInstallCommand(env, "auto"));
    },
    launchDesktop(env: DesktopEnvironment) {
      controller.sendInput(buildDesktopLaunchCommand(env));
    },
    stopDesktop() {
      controller.sendInput(buildDesktopStopCommand());
    },
    setViewMode(mode: ViewMode) {
      fbCanvas?.setViewMode(mode);
    },
    setMouseButton(button: MouseButtonMode) {
      fbCanvas?.setMouseButton(button);
    },
    async exec(reqId: string, command: string, timeoutMs = 30000) {
      const kernel = controller.getKernel();
      if (!kernel || typeof kernel.exec !== "function") {
        host?.onExecResult?.(
          serializeBridgePayload({
            reqId,
            stdout: "",
            stderr: "",
            exitCode: -1,
            error: "Linux kernel is not running"
          })
        );
        return;
      }
      try {
        const res = await kernel.exec("/bin/sh", ["-c", command], {
          encoding: "utf8",
          timeout: timeoutMs
        });
        const rawRes = res as { stdout?: string; stderr?: string; exitCode?: number; code?: number };
        const exitCode =
          typeof rawRes.exitCode === "number"
            ? rawRes.exitCode
            : typeof rawRes.code === "number"
              ? rawRes.code
              : 0;
        host?.onExecResult?.(
          serializeBridgePayload({
            reqId,
            stdout: rawRes.stdout ?? "",
            stderr: rawRes.stderr ?? "",
            exitCode,
            error: null
          })
        );
      } catch (err) {
        host?.onExecResult?.(
          serializeBridgePayload({
            reqId,
            stdout: "",
            stderr: "",
            exitCode: -1,
            error: err instanceof Error ? err.message : String(err)
          })
        );
      }
    },
    async sync() {
      try {
        await controller.sync();
      } catch (err) {
        host?.onRuntimeLog(`Disk sync failed: ${err instanceof Error ? err.message : String(err)}`);
      }
    },
    getState() {
      return controller.getState();
    }
  };
  if (typeof window !== "undefined") {
    window.linuxbox = api;
    window.ultimatoolLinux = api;
  }
  return api;
}
