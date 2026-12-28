import { describe, expect, it, vi } from "vitest";
import {
  base64ToBytes,
  bytesToBase64,
  sanitizeSharedFilename,
  UnkernelController,
  type KernelHandleLike,
  type SharedFsLike,
  type UnkernelSdk
} from "./unkernelController";
import { attachWindowBridge, serializeBridgePayload } from "./bridge";

function createFakeFs(): SharedFsLike {
  const files = new Map<string, Uint8Array>();
  return {
    writeFile(path, content) {
      const bytes = typeof content === "string" ? new TextEncoder().encode(content) : content;
      files.set(path, bytes);
    },
    readFile(path) {
      const found = files.get(path);
      if (!found) throw new Error(`ENOENT: ${path}`);
      return found;
    },
    list() {
      return [...files.keys()].map((k) => k.replace(/^\//, ""));
    }
  };
}

function createMockSdk(supportOk = true) {
  let outputListener: ((bytes: Uint8Array) => void) | null = null;
  let resolveExit!: (r: { code: number; kind: string }) => void;
  const written: string[] = [];
  const resizes: Array<[number, number]> = [];
  let stopCalled = false;

  const exited = new Promise<{ code: number; kind: string }>((r) => {
    resolveExit = r;
  });

  const handle: KernelHandleLike = {
    exited,
    onOutput(listener) {
      outputListener = listener;
      return () => {
        outputListener = null;
      };
    },
    write(data) {
      const text = typeof data === "string" ? data : new TextDecoder().decode(data);
      written.push(text);
      outputListener?.(new TextEncoder().encode(`echo:${text}`));
    },
    resize(cols, rows) {
      resizes.push([cols, rows]);
    },
    async stop(res) {
      stopCalled = true;
      const result = { code: res?.code ?? 0, kind: "stop" };
      resolveExit(result);
      return result;
    }
  };

  const sdk: UnkernelSdk = {
    async checkSupport() {
      return {
        ok: supportOk,
        wasm: true,
        bigint: true,
        jspi: supportOk,
        problems: supportOk ? [] : ["WebAssembly.Suspending (JSPI) missing"]
      };
    },
    createMemoryFs: () => createFakeFs(),
    async createKernel() {
      return handle;
    }
  };

  return { sdk, written, resizes, wasStopped: () => stopCalled };
}

describe("UnkernelController unit & mocked integration", () => {
  it("transitions idle -> checking -> booting -> running -> stopped and streams I/O", async () => {
    const mock = createMockSdk(true);
    const states: string[] = [];
    const outputs: string[] = [];
    const callbacks: string[] = [];

    const controller = new UnkernelController(mock.sdk, {
      onStateChange: (s) => states.push(s),
      onOutput: (b) => outputs.push(new TextDecoder().decode(b)),
      emitDebugCallback: (label) => {
        callbacks.push(label);
      }
    });

    expect(controller.getState()).toBe("idle");
    await controller.boot({ cols: 100, rows: 30 });
    expect(controller.getState()).toBe("running");

    controller.sendInput("uname -a\n");
    controller.resize(120, 40);
    expect(mock.written).toEqual(["uname -a\n"]);
    expect(mock.resizes).toEqual([[120, 40]]);
    expect(outputs.join("")).toContain("echo:uname -a");

    await controller.stop();
    expect(controller.getState()).toBe("stopped");
    expect(mock.wasStopped()).toBe(true);
    expect(states).toEqual(["checking", "booting", "running", "stopped"]);
    expect(callbacks).toEqual(["unkernel:support-checked", "unkernel:booted"]);
  });

  it("moves to error state when JSPI is unavailable", async () => {
    const mock = createMockSdk(false);
    const controller = new UnkernelController(mock.sdk);

    await expect(controller.boot()).rejects.toThrow(/JSPI/);
    expect(controller.getState()).toBe("error");
    expect(controller.getLastError()).toContain("JSPI");
  });

  it("imports, lists, and exports files through /shared MemoryFs and bridge", async () => {
    const mock = createMockSdk(true);
    const controller = new UnkernelController(mock.sdk);
    await controller.boot();

    const api = attachWindowBridge(controller);
    const payload = bytesToBase64(new TextEncoder().encode("hello linuxbox"));
    const guestPath = api.importFile("../../notes.txt", payload);

    expect(guestPath).toBe("/shared/notes.txt");
    expect(JSON.parse(api.listSharedFiles())).toEqual(["notes.txt"]);
    const exported = new TextDecoder().decode(base64ToBytes(api.exportFile("notes.txt")));
    expect(exported).toBe("hello linuxbox");
    expect(serializeBridgePayload({ ok: true })).toBe('{"ok":true}');
  });

  it("rejects invalid shared filenames", () => {
    expect(() => sanitizeSharedFilename("..")).toThrow();
    expect(() => sanitizeSharedFilename("   ")).toThrow();
    expect(sanitizeSharedFilename("a/b/script.sh")).toBe("script.sh");
  });

  it("requests 2048 MiB by default and falls back 2048 -> 1536 -> 1024 on allocation error", async () => {
    const mock = createMockSdk(true);
    const requestedMems: number[] = [];
    const fallbackSdk: UnkernelSdk = {
      ...mock.sdk,
      async createKernel(opts) {
        requestedMems.push(opts.memoryMiB ?? 0);
        if ((opts.memoryMiB ?? 0) > 1024) {
          throw new RangeError("WebAssembly.Memory(): could not allocate memory");
        }
        return mock.sdk.createKernel(opts);
      }
    };

    const controller = new UnkernelController(fallbackSdk);
    await controller.boot();
    expect(controller.getState()).toBe("running");
    expect(requestedMems).toEqual([2048, 1536, 1024]);
  });

  it("attaches persistent ext4 kwdata disk spec by default for distro boots and forwards sync()", async () => {
    const mock = createMockSdk(true);
    let capturedDisks: unknown[] | undefined;
    let synced = false;
    const diskSdk: UnkernelSdk = {
      ...mock.sdk,
      async createKernel(opts) {
        capturedDisks = opts.disks;
        const h = await mock.sdk.createKernel(opts);
        return {
          ...h,
          async sync() {
            synced = true;
          }
        };
      }
    };

    const controller = new UnkernelController(diskSdk);
    await controller.boot({ distroUrl: "http://127.0.0.1:41234/debian.erofs", distroName: "Debian 13" });
    expect(capturedDisks).toEqual([
      {
        kind: "data",
        template: "bundled",
        name: "kwdata",
        backend: "idb",
        size: 2 * 1024 * 1024 * 1024
      }
    ]);
    const api = attachWindowBridge(controller);
    await api.sync();
    expect(synced).toBe(true);
  });

  it("falls back to ephemeral boot if persistent data disk fails to open", async () => {
    const mock = createMockSdk(true);
    const attempts: Array<unknown[] | undefined> = [];
    const flakyDiskSdk: UnkernelSdk = {
      ...mock.sdk,
      async createKernel(opts) {
        attempts.push(opts.disks);
        if (opts.disks && opts.disks.length > 0) {
          throw new Error("IndexedDB unavailable in this WebView");
        }
        return mock.sdk.createKernel(opts);
      }
    };

    const controller = new UnkernelController(flakyDiskSdk);
    await controller.boot({ distroUrl: "http://127.0.0.1:41234/debian.erofs", distroName: "Debian 13" });
    expect(controller.getState()).toBe("running");
    expect(attempts.length).toBe(2);
    expect(attempts[0]?.length).toBe(1);
    expect(attempts[1]).toBeUndefined();
  });
});
