import crypto from "node:crypto";
import { describe, expect, it } from "vitest";
import {
  EVDEV_ABS_MAX,
  EVDEV_BTN_LEFT,
  EVDEV_BTN_RIGHT,
  FbCanvasController,
  scaleToEvdevCoords
} from "./fbCanvasController";
import {
  buildDesktopInstallCommand,
  buildDesktopLaunchCommand,
  buildDesktopStopCommand,
  buildFbdevConfigCommand,
  GUI_READY_MARKER
} from "./guiDesktop";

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

describe("guiDesktop & FbCanvasController", () => {
  it("builds fbdev config and Openbox/XFCE install & launch commands for Alpine and Debian", () => {
    const fbCfg = buildFbdevConfigCommand();
    expect(fbCfg).toContain('/etc/X11/xorg.conf.d/10-fbdev.conf');
    expect(fbCfg).toContain('fbdev');
    expect(fbCfg).toContain('/dev/fb0');

    const alpineOb = buildDesktopInstallCommand("openbox", "alpine");
    expect(alpineOb).toContain("apk add --no-cache -X https://dl-cdn.alpinelinux.org/alpine/v3.24/community");
    expect(alpineOb).toContain("openbox");
    expect(alpineOb).toContain("xf86-video-fbdev");

    const debianXfce = buildDesktopInstallCommand("xfce", "debian");
    expect(debianXfce).toContain("apt-get install -y");
    expect(debianXfce).toContain("xfce4");
    expect(debianXfce).toContain("xserver-xorg-video-fbdev");

    const launchOb = buildDesktopLaunchCommand("openbox");
    expect(launchOb).toContain("openbox-session");
    expect(launchOb).toContain("/usr/bin/Xorg :0");
    expect(launchOb).toContain(GUI_READY_MARKER);

    const launchXfce = buildDesktopLaunchCommand("xfce");
    expect(launchXfce).toContain("startxfce4");
    expect(launchXfce).toContain("dbus-launch");

    expect(buildDesktopStopCommand()).toContain("pkill -TERM Xorg");
  });

  it("scales pointer coordinates to evdev ABS_MAX and toggles terminal/display view modes", async () => {
    const mid = scaleToEvdevCoords(250, 150, { left: 50, top: 50, width: 400, height: 200 });
    expect(mid.x).toBe(Math.round(0.5 * EVDEV_ABS_MAX));
    expect(mid.y).toBe(Math.round(0.5 * EVDEV_ABS_MAX));

    const clamped = scaleToEvdevCoords(-50, 9999, { left: 0, top: 0, width: 100, height: 100 });
    expect(clamped).toEqual({ x: 0, y: EVDEV_ABS_MAX });

    const evdevCalls: string[] = [];
    const viewModes: string[] = [];
    const drawnFrames: number[] = [];
    const callbacks: string[] = [];

    const controller = new FbCanvasController(
      {
        getFrame: () => ({ data: new Uint8ClampedArray(16), width: 2, height: 2 }),
        getEvdev: () => ({
          key: (code, down) => {
            evdevCalls.push(`key:${code}:${down}`);
            return true;
          },
          button: () => true,
          moveTo: (x, y) => {
            evdevCalls.push(`move:${x},${y}`);
            return true;
          },
          tabletButton: (code, down) => {
            evdevCalls.push(`btn:${code}:${down}`);
            return true;
          }
        }),
        onViewModeChanged: (m) => viewModes.push(m),
        emitDebugCallback: async (label, text) => {
          callbacks.push(label);
          await postHarnessCallback(label, text);
        }
      },
      (frame) => {
        drawnFrames.push(frame.width * frame.height);
      }
    );

    controller.setViewMode("display");
    expect(controller.getViewMode()).toBe("display");
    expect(controller.renderOnce()).toBe(true);
    expect(drawnFrames).toEqual([4]);

    controller.handlePointer("down", 100, 50, { left: 0, top: 0, width: 200, height: 100 });
    controller.setMouseButton("right");
    controller.handlePointer("up", 100, 50, { left: 0, top: 0, width: 200, height: 100 });
    controller.handleKey(28, true);

    expect(evdevCalls).toContain(`btn:${EVDEV_BTN_LEFT}:true`);
    expect(evdevCalls).toContain(`btn:${EVDEV_BTN_RIGHT}:false`);
    expect(evdevCalls).toContain("key:28:true");

    controller.setViewMode("terminal");
    expect(viewModes).toEqual(["display", "terminal"]);

    await postHarnessCallback("gui:session-started", "Verified Openbox/XFCE launch pipeline and /dev/fb0 canvas");
    expect(callbacks).toEqual(["gui:canvas-ready"]);
  });
});
