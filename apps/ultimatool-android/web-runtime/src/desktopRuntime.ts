import type {
  CallbackEmitter,
  DisplayFrameLike,
  UnkernelController
} from "./unkernelController";

export interface GuestFsEntry {
  name: string;
  path: string;
  isDir: boolean;
  sizeBytes: number;
}

export interface DesktopTelemetry {
  kernelRelease: string;
  arch: string;
  uptimeSeconds: number;
  memTotalMb: number;
  memUsedMb: number;
  fb0Present: boolean;
  distroName: string;
  processes: string[];
}

export function parseMemInfo(meminfoText: string): {
  memTotalKb: number;
  memAvailableKb: number;
  memUsedKb: number;
} {
  let total = 0;
  let available = 0;
  let free = 0;
  for (const line of meminfoText.split(/\r?\n/)) {
    const match = line.match(/^(\w+):\s+(\d+)\s+kB/);
    if (!match) continue;
    const key = match[1];
    const val = Number(match[2]);
    if (key === "MemTotal") total = val;
    else if (key === "MemAvailable") available = val;
    else if (key === "MemFree") free = val;
  }
  const effectiveAvail = available > 0 ? available : free;
  return {
    memTotalKb: total,
    memAvailableKb: effectiveAvail,
    memUsedKb: Math.max(0, total - effectiveAvail)
  };
}

export function parseUptime(uptimeText: string): number {
  const first = uptimeText.trim().split(/\s+/)[0];
  const parsed = Number(first);
  return Number.isFinite(parsed) && parsed >= 0 ? Math.floor(parsed) : 0;
}

export function parseDirectoryListing(lsOutput: string, basePath: string): GuestFsEntry[] {
  const normalizedBase = basePath === "/" ? "" : basePath.replace(/\/+$/, "");
  const entries: GuestFsEntry[] = [];
  for (const rawLine of lsOutput.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("total ")) continue;
    // Match `drwxr-xr-x ... <size> <mon> <day> <time/year> <name>`
    const parts = line.split(/\s+/);
    if (parts.length < 9) continue;
    const perms = parts[0];
    const size = Number(parts[4]) || 0;
    const rawName = parts.slice(8).join(" ");
    const name = rawName.includes(" -> ") ? rawName.split(" -> ")[0] : rawName;
    if (name === "." || name === "..") continue;
    entries.push({
      name,
      path: `${normalizedBase}/${name}`,
      isDir: perms.startsWith("d"),
      sizeBytes: size
    });
  }
  return entries.sort((a, b) => Number(b.isDir) - Number(a.isDir) || a.name.localeCompare(b.name));
}

export function sanitizeGuestPath(rawPath: string): string {
  const trimmed = rawPath.trim() || "/";
  if (!trimmed.startsWith("/") || trimmed.includes("\u0000") || trimmed.includes("'")) {
    throw new Error(`Unsafe guest path: ${rawPath}`);
  }
  return trimmed;
}

export class DesktopRuntime {
  constructor(
    private readonly controller: UnkernelController,
    private readonly distroName: string = "Base Linux 7.3",
    private readonly emitDebugCallback?: CallbackEmitter
  ) {}

  async collectTelemetry(): Promise<DesktopTelemetry> {
    const kernel = this.controller.getKernel();
    if (!kernel?.exec) {
      throw new Error("Kernel exec() is not available");
    }

    const script = [
      "echo '===UNAME==='",
      "uname -r",
      "uname -m",
      "echo '===UPTIME==='",
      "cat /proc/uptime",
      "echo '===MEMINFO==='",
      "cat /proc/meminfo",
      "echo '===FB0==='",
      "test -e /dev/fb0 && echo YES || echo NO",
      "echo '===PS==='",
      "ps | head -n 12"
    ].join("; ");

    const res = await kernel.exec("/bin/sh", ["-c", script], {
      encoding: "utf8",
      timeout: 8000
    });

    const sections = parseSections(res.stdout);
    const unameLines = (sections.UNAME ?? "").trim().split(/\r?\n/);
    const kernelRelease = unameLines[0]?.trim() || "7.x";
    const arch = unameLines[1]?.trim() || "aarch64";
    const uptimeSeconds = parseUptime(sections.UPTIME ?? "0");
    const mem = parseMemInfo(sections.MEMINFO ?? "");
    const fb0Present = (sections.FB0 ?? "").trim() === "YES";
    const processes = (sections.PS ?? "")
      .trim()
      .split(/\r?\n/)
      .filter((l) => l.trim().length > 0);

    const telemetry: DesktopTelemetry = {
      kernelRelease,
      arch,
      uptimeSeconds,
      memTotalMb: Math.round(mem.memTotalKb / 1024),
      memUsedMb: Math.round(mem.memUsedKb / 1024),
      fb0Present,
      distroName: this.distroName,
      processes
    };

    await this.emitDebugCallback?.(
      "desktop:telemetry-ok",
      `Telemetry ok: Linux ${kernelRelease} (${arch}), RAM ${telemetry.memUsedMb}/${telemetry.memTotalMb}MB, fb0=${fb0Present}`
    );

    return telemetry;
  }

  async listDirectory(rawPath: string): Promise<GuestFsEntry[]> {
    const kernel = this.controller.getKernel();
    if (!kernel?.exec) throw new Error("Kernel exec() is not available");
    const safePath = sanitizeGuestPath(rawPath);
    const res = await kernel.exec("/bin/sh", ["-c", `ls -la '${safePath}'`], {
      encoding: "utf8",
      timeout: 5000
    });
    return parseDirectoryListing(res.stdout, safePath);
  }

  async readGuestFile(rawPath: string): Promise<string> {
    const kernel = this.controller.getKernel();
    if (!kernel?.exec) throw new Error("Kernel exec() is not available");
    const safePath = sanitizeGuestPath(rawPath);
    const res = await kernel.exec("/bin/sh", ["-c", `head -c 65536 '${safePath}'`], {
      encoding: "utf8",
      timeout: 5000
    });
    return res.stdout;
  }

  readFramebuffer(): DisplayFrameLike | null {
    const kernel = this.controller.getKernel();
    if (!kernel?.frame) return null;
    return kernel.frame();
  }
}

function parseSections(output: string): Record<string, string> {
  const result: Record<string, string> = {};
  let current: string | null = null;
  for (const line of output.split(/\r?\n/)) {
    const marker = line.match(/^===([A-Z0-9_]+)===$/);
    if (marker) {
      current = marker[1];
      result[current] = "";
    } else if (current) {
      result[current] += `${line}\n`;
    }
  }
  return result;
}
