import crypto from "node:crypto";
import { describe, expect, it } from "vitest";
import { attachWindowBridge } from "./bridge";
import {
  buildMultitoolInstallCommand,
  MULTITOOL_DONE_MARKER,
  MULTITOOL_INSTALL_URL,
  MULTITOOL_PREREQ_PACKAGES
} from "./multitoolInstaller";
import type { UnkernelController } from "./unkernelController";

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

describe("multitoolInstaller", () => {
  it("builds glibc-guarded Debian installer command using official harness-multitool.dev script", async () => {
    const cmd = buildMultitoolInstallCommand();

    expect(cmd).toContain("ldd --version");
    expect(cmd).toContain("apt-get install -y --no-install-recommends");
    for (const pkg of MULTITOOL_PREREQ_PACKAGES) {
      expect(cmd).toContain(pkg);
    }
    expect(cmd).toContain(
      `curl --proto '=https' --tlsv1.2 -sSf ${MULTITOOL_INSTALL_URL} | sh -s -- --no-service`
    );
    expect(cmd).toContain('export PATH="$HOME/.local/bin:/usr/local/bin:$PATH"');
    expect(cmd).toContain("multitool --version");
    expect(cmd).toContain(MULTITOOL_DONE_MARKER);
    expect(cmd.endsWith("\n")).toBe(true);

    const sentInputs: string[] = [];
    const fakeController = {
      sendInput(data: string) {
        sentInputs.push(data);
      },
      getState: () => "running"
    } as unknown as UnkernelController;

    const api = attachWindowBridge(fakeController);
    api.installMultitool();
    expect(sentInputs).toEqual([cmd]);

    await postHarnessCallback(
      "multitool:script-ready",
      "Verified Multitool Debian installer command and bridge wiring"
    );
  });
});
