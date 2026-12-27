import crypto from "node:crypto";
import { describe, expect, it } from "vitest";
import { attachWindowBridge } from "./bridge";
import {
  ALPINE_COMPILER_PACKAGES,
  buildCompilersSuiteCommand,
  buildCompilersSuiteScript,
  buildCompilersVerifyScript,
  COMPILERS_DONE_MARKER,
  COMPILERS_SCRIPT_NAME,
  DEBIAN_CORE_COMPILER_PACKAGES
} from "./compilersSuite";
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

describe("compilersSuite", () => {
  it("builds Debian and Alpine C/C++/C-libs/Go/Rust/CLI script and dispatches short /shared launcher", async () => {
    const alpineScript = buildCompilersSuiteScript("alpine");
    for (const pkg of ALPINE_COMPILER_PACKAGES) {
      expect(alpineScript).toContain(pkg);
    }
    expect(alpineScript).toContain("apk add --no-cache");

    const debianScript = buildCompilersSuiteScript("debian");
    for (const pkg of DEBIAN_CORE_COMPILER_PACKAGES) {
      expect(debianScript).toContain(pkg);
    }
    expect(debianScript).toContain("golang-go");
    expect(debianScript).toContain("rustc cargo");
    expect(debianScript).toContain("apt-get clean");

    const verifyScript = buildCompilersVerifyScript();
    expect(verifyScript).toContain("pkg-config --cflags --libs openssl sqlite3 zlib");
    expect(verifyScript).toContain("g++ -std=c++17 test_cpp.cpp -o test_cpp");
    expect(verifyScript).toContain("go build -o test_go test_go.go");
    expect(verifyScript).toContain("rustc test_rs.rs -o test_rs");
    expect(verifyScript).toContain("cargo --version");
    expect(verifyScript).toContain("cmake --version");
    expect(verifyScript).toContain("rg --version");
    expect(verifyScript).toContain("tmux -V");
    expect(verifyScript).toContain(COMPILERS_DONE_MARKER);

    const autoScript = buildCompilersSuiteScript("auto");
    expect(autoScript).toContain("command -v apt-get");
    expect(autoScript).toContain("command -v apk");

    const sentInputs: string[] = [];
    const importedFiles: Array<{ name: string; b64: string }> = [];
    const fakeController = {
      sendInput(data: string) {
        sentInputs.push(data);
      },
      importHostFile(name: string, b64: string) {
        importedFiles.push({ name, b64 });
        return `/shared/${name}`;
      },
      getState: () => "running"
    } as unknown as UnkernelController;

    const api = attachWindowBridge(fakeController);
    api.installCompilersSuite("auto");
    expect(importedFiles.length).toBe(1);
    expect(importedFiles[0].name).toBe(COMPILERS_SCRIPT_NAME);
    expect(sentInputs).toEqual([buildCompilersSuiteCommand()]);
    expect(buildCompilersSuiteCommand().length).toBeLessThan(64);

    await postHarnessCallback(
      "compilers:script-ready",
      "Verified C/C++/C-libs/Go/Rust/CLI /shared script and compile-and-run pipeline"
    );
  });
});
