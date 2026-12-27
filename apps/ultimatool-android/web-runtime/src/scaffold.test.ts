import { describe, expect, it } from "vitest";
import { describeRuntime, RUNTIME_VERSION } from "./version";

describe("web-runtime scaffold", () => {
  it("reports runtime version", () => {
    expect(RUNTIME_VERSION).toBe("0.2.0");
    expect(describeRuntime()).toContain("LinuxBox web-runtime");
  });
});
