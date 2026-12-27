import { describe, expect, it } from "vitest";
import {
  DesktopRuntime,
  parseDirectoryListing,
  parseMemInfo,
  parseUptime,
  sanitizeGuestPath
} from "./desktopRuntime";
import {
  UnkernelController,
  type KernelHandleLike,
  type UnkernelSdk
} from "./unkernelController";

describe("DesktopRuntime unit & mocked integration", () => {
  it("parses /proc/meminfo, /proc/uptime, and ls -la output", () => {
    const mem = parseMemInfo(
      "MemTotal:       262144 kB\nMemFree:        100000 kB\nMemAvailable:   196608 kB\n"
    );
    expect(mem.memTotalKb).toBe(262144);
    expect(mem.memUsedKb).toBe(65536);

    expect(parseUptime("142.87 120.11\n")).toBe(142);

    const ls = [
      "total 12",
      "drwxr-xr-x    2 root     root            40 Dec 20 22:00 .",
      "drwxr-xr-x    2 root     root            40 Dec 20 22:00 ..",
      "drwxr-xr-x    2 root     root            40 Dec 20 22:00 shared",
      "-rw-r--r--    1 root     root           128 Dec 20 22:00 readme.txt"
    ].join("\n");
    const entries = parseDirectoryListing(ls, "/");
    expect(entries).toEqual([
      { name: "shared", path: "/shared", isDir: true, sizeBytes: 40 },
      { name: "readme.txt", path: "/readme.txt", isDir: false, sizeBytes: 128 }
    ]);
  });

  it("rejects unsafe guest paths", () => {
    expect(() => sanitizeGuestPath("relative/path")).toThrow();
    expect(() => sanitizeGuestPath("/etc/';rm -rf /")).toThrow();
    expect(sanitizeGuestPath("/shared")).toBe("/shared");
  });

  it("collects telemetry, lists directories, and reads framebuffer with mocked kernel", async () => {
    const callbacks: string[] = [];
    const fakeFrame = { data: new Uint8ClampedArray(16), width: 2, height: 2 };
    const handle: KernelHandleLike = {
      exited: new Promise(() => {}),
      onOutput: () => () => {},
      write: () => {},
      resize: () => {},
      frame: () => fakeFrame,
      async exec(_file, args) {
        const cmd = args?.[1] ?? "";
        if (cmd.includes("===UNAME===")) {
          return {
            code: 0,
            stderr: "",
            stdout: [
              "===UNAME===",
              "7.3.8+",
              "aarch64",
              "===UPTIME===",
              "19.50 18.00",
              "===MEMINFO===",
              "MemTotal:       262144 kB",
              "MemAvailable:   131072 kB",
              "===FB0===",
              "YES",
              "===PS===",
              "PID USER COMMAND",
              "1 root /init"
            ].join("\n")
          };
        }
        return {
          code: 0,
          stderr: "",
          stdout: "drwxr-xr-x 2 root root 40 Dec 20 22:00 shared\n"
        };
      },
      async stop() {
        return { code: 0, kind: "stop" };
      }
    };

    const sdk: UnkernelSdk = {
      checkSupport: async () => ({ ok: true, wasm: true, bigint: true, jspi: true, problems: [] }),
      createMemoryFs: () => ({ writeFile: () => {}, readFile: () => new Uint8Array(), list: () => [] }),
      createKernel: async () => handle
    };

    const controller = new UnkernelController(sdk, {
      emitDebugCallback: (label) => {
        callbacks.push(label);
      }
    });
    await controller.boot({ display: { width: 800, height: 600 } });

    const desktop = new DesktopRuntime(controller, "Ubuntu Overlay", (label) => {
      callbacks.push(label);
    });
    const telemetry = await desktop.collectTelemetry();
    expect(telemetry.kernelRelease).toBe("7.3.8+");
    expect(telemetry.memTotalMb).toBe(256);
    expect(telemetry.memUsedMb).toBe(128);
    expect(telemetry.fb0Present).toBe(true);
    expect(desktop.readFramebuffer()).toBe(fakeFrame);

    const dirs = await desktop.listDirectory("/");
    expect(dirs[0].name).toBe("shared");
    expect(callbacks).toContain("desktop:runtime-ready");
    expect(callbacks).toContain("desktop:telemetry-ok");
  });
});
