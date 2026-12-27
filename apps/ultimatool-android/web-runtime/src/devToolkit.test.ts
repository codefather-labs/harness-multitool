import { describe, expect, it } from "vitest";
import {
  ALPINE_DEV_PACKAGES,
  buildToolkitInstallCommand,
  DEBIAN_DEV_PACKAGES,
  TOOLKIT_DONE_MARKER
} from "./devToolkit";

describe("devToolkit", () => {
  it("builds alpine, debian, and auto-detect install commands with core packages", () => {
    const alpine = buildToolkitInstallCommand("alpine");
    expect(alpine).toContain("apk update");
    for (const pkg of ["curl", "wget", "python3", "git", "docker-cli"]) {
      expect(ALPINE_DEV_PACKAGES).toContain(pkg);
      expect(alpine).toContain(pkg);
    }
    expect(alpine).toContain(TOOLKIT_DONE_MARKER);

    const debian = buildToolkitInstallCommand("debian");
    expect(debian).toContain("apt-get update");
    for (const pkg of ["curl", "wget", "python3", "git", "docker.io", "systemd"]) {
      expect(DEBIAN_DEV_PACKAGES).toContain(pkg);
      expect(debian).toContain(pkg);
    }

    const auto = buildToolkitInstallCommand("auto");
    expect(auto).toContain("command -v apt-get");
    expect(auto).toContain("command -v apk");
  });
});
