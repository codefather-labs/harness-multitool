export type ControllerState =
  | "idle"
  | "checking"
  | "booting"
  | "running"
  | "stopped"
  | "error";

export interface SupportReportLike {
  ok: boolean;
  wasm: boolean;
  bigint: boolean;
  jspi: boolean;
  memory64?: boolean;
  problems: string[];
}

export interface ExitResultLike {
  code: number;
  kind: string;
}

export interface DisplayFrameLike {
  data: Uint8ClampedArray;
  width: number;
  height: number;
}

export interface EvdevLike {
  key(code: number, down: boolean): boolean;
  button(code: number, down: boolean): boolean;
  moveTo(x: number, y: number): boolean;
  tabletButton(code: number, down: boolean): boolean;
}

export interface ExecResultLike {
  stdout: string;
  stderr: string;
  code: number;
}

export interface KernelHandleLike {
  readonly exited: Promise<ExitResultLike>;
  readonly evdev?: EvdevLike;
  onOutput(listener: (bytes: Uint8Array) => void): () => void;
  write(data: Uint8Array | string): void;
  resize(cols: number, rows: number): void;
  mount?(path: string, fs: SharedFsLike): Promise<unknown>;
  exec?(
    file: string,
    args?: readonly string[],
    opts?: { encoding?: "utf8"; timeout?: number }
  ): Promise<ExecResultLike>;
  frame?(): DisplayFrameLike | null;
  sync?(): Promise<void>;
  stop(res?: { code?: number; reason?: string }): Promise<ExitResultLike>;
}

export interface SharedFsLike {
  writeFile(path: string, content: Uint8Array | string): void;
  readFile(path: string): Uint8Array;
  list(path?: string): string[];
}

export const DEFAULT_DATA_DISK_BYTES = 2 * 1024 * 1024 * 1024;

export const DEFAULT_DATA_DISK_SPEC = {
  kind: "data" as const,
  template: "bundled" as const,
  name: "kwdata",
  backend: "idb" as const,
  size: DEFAULT_DATA_DISK_BYTES
};

export interface BootOptions {
  distroUrl?: string;
  distroName?: string;
  kernelUrl?: string;
  memoryMiB?: number;
  cols?: number;
  rows?: number;
  display?: { width: number; height: number };
  net?: unknown;
  disks?: unknown[];
  persistentDisk?: boolean;
}

export interface UnkernelSdk {
  checkSupport(): Promise<SupportReportLike>;
  createMemoryFs(): SharedFsLike;
  createKernel(opts: {
    distro?: string;
    kernel?: string;
    memoryMiB?: number;
    cols?: number;
    rows?: number;
    display?: { width: number; height: number };
    net?: unknown;
    disks?: unknown[];
    mounts?: Record<string, SharedFsLike>;
  }): Promise<KernelHandleLike>;
}

export type CallbackEmitter = (label: string, text: string) => void | Promise<void>;

export interface ControllerCallbacks {
  onStateChange?: (state: ControllerState, detail?: string) => void;
  onOutput?: (chunk: Uint8Array) => void;
  onSupportReport?: (report: SupportReportLike) => void;
  emitDebugCallback?: CallbackEmitter;
}

export function sanitizeSharedFilename(name: string): string {
  const cleaned = name.replace(/\\/g, "/").split("/").pop()?.trim() ?? "";
  if (!cleaned || cleaned === "." || cleaned === "..") {
    throw new Error(`Invalid shared filename: "${name}"`);
  }
  return cleaned;
}

export function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i++) {
    binary += String.fromCharCode(bytes[i]);
  }
  return btoa(binary);
}

export function base64ToBytes(base64: string): Uint8Array {
  const binary = atob(base64);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

export class UnkernelController {
  private state: ControllerState = "idle";
  private lastError: string | null = null;
  private supportReport: SupportReportLike | null = null;
  private kernel: KernelHandleLike | null = null;
  private sharedFs: SharedFsLike | null = null;
  private unsubscribeOutput: (() => void) | null = null;

  constructor(
    private readonly sdk: UnkernelSdk,
    private readonly callbacks: ControllerCallbacks = {}
  ) {}

  getState(): ControllerState {
    return this.state;
  }

  getLastError(): string | null {
    return this.lastError;
  }

  getSupportReport(): SupportReportLike | null {
    return this.supportReport;
  }

  getKernel(): KernelHandleLike | null {
    return this.kernel;
  }

  private setState(next: ControllerState, detail?: string): void {
    this.state = next;
    if (next === "error") {
      this.lastError = detail ?? "Unknown error";
    } else if (next === "running" || next === "booting") {
      this.lastError = null;
    }
    this.callbacks.onStateChange?.(next, detail);
  }

  async checkEnvironment(): Promise<SupportReportLike> {
    this.setState("checking");
    const report = await this.sdk.checkSupport();
    this.supportReport = report;
    this.callbacks.onSupportReport?.(report);
    await this.callbacks.emitDebugCallback?.(
      "unkernel:support-checked",
      `Support check ok=${report.ok} jspi=${report.jspi} wasm=${report.wasm}`
    );
    if (!report.ok) {
      const reason =
        report.problems.length > 0
          ? report.problems.join("; ")
          : "WebAssembly JSPI is not supported in this runtime";
      this.setState("error", reason);
    }
    return report;
  }

  async boot(options: BootOptions = {}): Promise<void> {
    if (this.kernel) {
      await this.stop();
    }

    const report = await this.checkEnvironment();
    if (!report.ok) {
      throw new Error(this.lastError ?? "Environment does not support unkernel");
    }

    this.setState("booting", options.distroUrl ? "distro" : "base");
    try {
      this.sharedFs = this.sdk.createMemoryFs();
      const candidates =
        options.memoryMiB != null ? [options.memoryMiB] : [2048, 1536, 1024];
      const baseOpts = {
        distro: options.distroUrl,
        kernel: options.kernelUrl,
        cols: options.cols ?? 80,
        rows: options.rows ?? 24,
        display: options.display,
        net: options.net
      };
      const desiredDisks =
        options.disks !== undefined
          ? options.disks
          : options.persistentDisk !== false && Boolean(options.distroUrl)
            ? [DEFAULT_DATA_DISK_SPEC]
            : undefined;
      const diskAttempts: Array<unknown[] | undefined> =
        desiredDisks && desiredDisks.length > 0 ? [desiredDisks, undefined] : [undefined];

      let kernel: KernelHandleLike | null = null;
      let lastMemErr: unknown = null;
      outer: for (const disks of diskAttempts) {
        for (const mem of candidates) {
          try {
            kernel = await this.sdk.createKernel({
              ...baseOpts,
              ...(disks ? { disks } : {}),
              memoryMiB: mem
            });
            break outer;
          } catch (memErr) {
            lastMemErr = memErr;
            const msg = memErr instanceof Error ? memErr.message : String(memErr);
            const isMemError = /memory|allocat|out of memory|oom/i.test(msg);
            if (!isMemError && disks) {
              // Non-memory error with persistent disk (e.g. IDB unavailable/locked) — retry ephemeral
              break;
            }
          }
        }
      }
      if (!kernel) {
        throw lastMemErr ?? new Error("Failed to allocate kernel memory");
      }
      this.kernel = kernel;
      this.unsubscribeOutput = kernel.onOutput((bytes) => {
        this.callbacks.onOutput?.(bytes);
      });
      if (kernel.mount) {
        await kernel.mount("/shared", this.sharedFs);
      }
      this.setState("running", options.distroName ?? options.distroUrl ?? "Linux 7.x (base)");
      await this.callbacks.emitDebugCallback?.(
        "unkernel:booted",
        `Booted Linux kernel (${options.distroName ?? options.distroUrl ?? "base"})`
      );
      if (options.display) {
        await this.callbacks.emitDebugCallback?.(
          "desktop:runtime-ready",
          `Desktop runtime ready with /dev/fb0 (${options.display.width}x${options.display.height})`
        );
      }

      kernel.exited
        .then((exit) => {
          if (this.kernel === kernel) {
            this.unsubscribeOutput?.();
            this.unsubscribeOutput = null;
            this.kernel = null;
            this.setState("stopped", `${exit.kind} (code ${exit.code})`);
          }
        })
        .catch((err) => {
          if (this.kernel === kernel) {
            this.kernel = null;
            this.setState("error", err instanceof Error ? err.message : String(err));
          }
        });
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      this.setState("error", message);
      throw err;
    }
  }

  sendInput(data: string): void {
    if (!this.kernel || this.state !== "running") {
      throw new Error("Kernel is not running");
    }
    this.kernel.write(data);
  }

  resize(cols: number, rows: number): void {
    if (cols <= 0 || rows <= 0) return;
    if (this.kernel && this.state === "running") {
      this.kernel.resize(cols, rows);
    }
  }

  importHostFile(name: string, base64Data: string): string {
    if (!this.sharedFs) {
      throw new Error("Shared filesystem is not mounted");
    }
    const safeName = sanitizeSharedFilename(name);
    const guestPath = `/${safeName}`;
    this.sharedFs.writeFile(guestPath, base64ToBytes(base64Data));
    return `/shared${guestPath}`;
  }

  exportHostFile(name: string): string {
    if (!this.sharedFs) {
      throw new Error("Shared filesystem is not mounted");
    }
    const safeName = sanitizeSharedFilename(name);
    const bytes = this.sharedFs.readFile(`/${safeName}`);
    return bytesToBase64(bytes);
  }

  listSharedFiles(): string[] {
    if (!this.sharedFs) return [];
    return this.sharedFs.list("/");
  }

  async sync(): Promise<boolean> {
    const active = this.kernel;
    if (!active || typeof active.sync !== "function") {
      return false;
    }
    await active.sync();
    return true;
  }

  async stop(): Promise<void> {
    const active = this.kernel;
    this.unsubscribeOutput?.();
    this.unsubscribeOutput = null;
    this.kernel = null;
    if (active) {
      await active.stop({ code: 0, reason: "user_stop" });
    }
    this.setState("stopped", "Stopped");
  }

  async reset(options: BootOptions = {}): Promise<void> {
    await this.stop();
    await this.boot(options);
  }
}
