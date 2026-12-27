import { describe, expect, it, vi } from "vitest";
import { attachWindowBridge, type AndroidBridgeHost } from "./bridge";
import { UnkernelController, type KernelHandleLike, type UnkernelSdk } from "./unkernelController";

function makeSdk(execImpl?: KernelHandleLike["exec"]): UnkernelSdk {
  const kernel: KernelHandleLike = {
    exited: new Promise(() => {}),
    onOutput: () => () => {},
    write: vi.fn(),
    resize: vi.fn(),
    exec: execImpl,
    stop: vi.fn(async () => ({ code: 0, kind: "stopped" }))
  };
  return {
    checkSupport: async () => ({ ok: true, wasm: true, bigint: true, jspi: true, problems: [] }),
    createMemoryFs: () => ({
      writeFile: vi.fn(),
      readFile: vi.fn(() => new Uint8Array()),
      list: vi.fn(() => [])
    }),
    createKernel: async () => kernel
  };
}

describe("ultimatoolLinux non-PTY exec() RPC bridge", () => {
  it("executes shell commands via kernel.exec and posts structured JSON to host.onExecResult", async () => {
    const execSpy = vi.fn(async () => ({ stdout: "hello-linux\n", stderr: "", code: 0 }));
    const controller = new UnkernelController(makeSdk(execSpy));
    await controller.boot({});

    const results: string[] = [];
    const host: AndroidBridgeHost = {
      onStateChanged: vi.fn(),
      onSupportReport: vi.fn(),
      onRuntimeLog: vi.fn(),
      onExecResult: (json) => results.push(json)
    };

    const api = attachWindowBridge(controller, undefined, undefined, host);
    await api.exec("req-1", "echo hello-linux", 5000);

    expect(execSpy).toHaveBeenCalledWith("/bin/sh", ["-c", "echo hello-linux"], {
      encoding: "utf8",
      timeout: 5000
    });
    expect(results).toHaveLength(1);
    expect(JSON.parse(results[0])).toEqual({
      reqId: "req-1",
      stdout: "hello-linux\n",
      stderr: "",
      exitCode: 0,
      error: null
    });
  });

  it("returns error payload when kernel is not booted", async () => {
    const controller = new UnkernelController(makeSdk());
    const results: string[] = [];
    const host: AndroidBridgeHost = {
      onStateChanged: vi.fn(),
      onSupportReport: vi.fn(),
      onRuntimeLog: vi.fn(),
      onExecResult: (json) => results.push(json)
    };

    const api = attachWindowBridge(controller, undefined, undefined, host);
    await api.exec("req-2", "uname -a", 5000);

    const parsed = JSON.parse(results[0]);
    expect(parsed.reqId).toBe("req-2");
    expect(parsed.exitCode).toBe(-1);
    expect(parsed.error).toContain("not running");
  });
});
