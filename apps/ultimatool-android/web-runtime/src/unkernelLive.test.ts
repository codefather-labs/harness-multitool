import crypto from "node:crypto";
import { describe, expect, it } from "vitest";
import { checkSupport, createKernel, MemoryFs } from "unkernel/node";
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
  if (!res.ok) {
    throw new Error(`Callback ${label} failed with status ${res.status}`);
  }
}

describe("Real unkernel Node.js Linux 7.x boot smoke test", () => {
  it(
    "boots real Linux kernel via unkernel and verifies uname -a output",
    async () => {
      const sdk: UnkernelSdk = {
        checkSupport: () => checkSupport(),
        createMemoryFs: () => new MemoryFs(),
        createKernel: (opts) => createKernel(opts as Parameters<typeof createKernel>[0])
      };

      const chunks: string[] = [];
      let promptSeen = false;
      let resolvePrompt!: () => void;
      const promptPromise = new Promise<void>((r) => {
        resolvePrompt = r;
      });
      let verifiedCommand = false;
      let resolveVerified!: () => void;
      const verifiedPromise = new Promise<void>((r) => {
        resolveVerified = r;
      });

      const controller = new UnkernelController(sdk, {
        onOutput(bytes) {
          const text = new TextDecoder().decode(bytes);
          chunks.push(text);
          const full = chunks.join("");
          if (!promptSeen && full.includes("~ #")) {
            promptSeen = true;
            resolvePrompt();
          }
          if (
            !verifiedCommand &&
            full.includes("from-host") &&
            full.includes("LINUXBOX_VERIFIED_42")
          ) {
            verifiedCommand = true;
            resolveVerified();
          }
        },
        emitDebugCallback: postHarnessCallback
      });

      await controller.boot({ memoryMiB: 128 });
      controller.importHostFile("hello.txt", Buffer.from("from-host").toString("base64"));

      await Promise.race([
        promptPromise,
        new Promise<never>((_, reject) =>
          setTimeout(() => reject(new Error(`Timed out waiting for shell prompt. Got:\n${chunks.join("")}`)), 10000)
        )
      ]);

      controller.sendInput('uname -a && cat /shared/hello.txt && printf "\\nLINUXBOX_%s_42\\n" VERIFIED\n');

      await Promise.race([
        verifiedPromise,
        new Promise<never>((_, reject) =>
          setTimeout(() => reject(new Error(`Timed out waiting for Linux output. Got:\n${chunks.join("")}`)), 25000)
        )
      ]);

      const fullOutput = chunks.join("");
      expect(fullOutput).toContain("Linux");
      expect(fullOutput).toContain("aarch64");
      expect(fullOutput).toContain("from-host");
      expect(fullOutput).toContain("LINUXBOX_VERIFIED_42");

      await postHarnessCallback(
        "unkernel:cmd-verified",
        "Verified real Linux aarch64 uname -a and /shared/hello.txt mount inside unkernel"
      );

      await controller.stop();
      expect(controller.getState()).toBe("stopped");
    },
    30000
  );
});
