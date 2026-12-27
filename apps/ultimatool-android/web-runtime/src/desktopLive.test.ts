import crypto from "node:crypto";
import { describe, expect, it } from "vitest";
import { checkSupport, createKernel, MemoryFs } from "unkernel/node";
import { DesktopRuntime } from "./desktopRuntime";
import { UnkernelController, type UnkernelSdk } from "./unkernelController";

async function postHarnessCallback(label: string, text: string): Promise<void> {
  const url = process.env.MULTITOOL_CALLBACK_URL;
  if (!url) return;
  const res = await fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      uuid: crypto.randomUUID(),
      type: "notification",
      label,
      text
    })
  });
  if (!res.ok) throw new Error(`Callback ${label} failed: ${res.status}`);
}

describe("Live unkernel DesktopRuntime (/dev/fb0 + /proc telemetry)", () => {
  it(
    "boots real Linux 7.3.8 with display enabled and reads /proc telemetry and root directory",
    async () => {
      const sdk: UnkernelSdk = {
        checkSupport: () => checkSupport(),
        createMemoryFs: () => new MemoryFs(),
        createKernel: (opts) => createKernel(opts as Parameters<typeof createKernel>[0])
      };

      const controller = new UnkernelController(sdk, {
        emitDebugCallback: postHarnessCallback
      });

      await controller.boot({
        memoryMiB: 128,
        display: { width: 640, height: 480 },
        distroName: "Base Linux 7.3"
      });

      const desktop = new DesktopRuntime(controller, "Base Linux 7.3", postHarnessCallback);
      const telemetry = await desktop.collectTelemetry();

      expect(telemetry.kernelRelease).toContain("7.");
      expect(telemetry.arch).toBe("aarch64");
      expect(telemetry.memTotalMb).toBeGreaterThan(32);
      expect(telemetry.fb0Present).toBe(true);
      expect(telemetry.processes.length).toBeGreaterThan(0);

      const entries = await desktop.listDirectory("/");
      const names = entries.map((e) => e.name);
      expect(names).toContain("proc");
      expect(names).toContain("shared");

      await controller.stop();
    },
    30000
  );
});
