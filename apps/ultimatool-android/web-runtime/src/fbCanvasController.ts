import type { CallbackEmitter, DisplayFrameLike, EvdevLike } from "./unkernelController";

export type ViewMode = "terminal" | "display";
export type MouseButtonMode = "left" | "right";

export const EVDEV_ABS_MAX = 32767;
export const EVDEV_BTN_LEFT = 272;
export const EVDEV_BTN_RIGHT = 273;

export interface RectLike {
  left: number;
  top: number;
  width: number;
  height: number;
}

export function scaleToEvdevCoords(
  clientX: number,
  clientY: number,
  rect: RectLike,
  absMax: number = EVDEV_ABS_MAX
): { x: number; y: number } {
  const nx = rect.width > 0 ? (clientX - rect.left) / rect.width : 0;
  const ny = rect.height > 0 ? (clientY - rect.top) / rect.height : 0;
  const clampedX = Math.max(0, Math.min(1, nx));
  const clampedY = Math.max(0, Math.min(1, ny));
  return {
    x: Math.round(clampedX * absMax),
    y: Math.round(clampedY * absMax)
  };
}

export interface FbCanvasHost {
  getFrame(): DisplayFrameLike | null;
  getEvdev(): EvdevLike | undefined;
  onViewModeChanged?(mode: ViewMode): void;
  onDisplayActiveChanged?(active: boolean, width: number, height: number): void;
  emitDebugCallback?: CallbackEmitter;
}

export class FbCanvasController {
  private viewMode: ViewMode = "terminal";
  private mouseButton: MouseButtonMode = "left";
  private rafId: number | null = null;
  private hasDrawnFrame = false;
  private canvasReadyEmitted = false;

  constructor(
    private readonly host: FbCanvasHost,
    private readonly drawFrameFn?: (frame: DisplayFrameLike) => void
  ) {}

  getViewMode(): ViewMode {
    return this.viewMode;
  }

  getMouseButton(): MouseButtonMode {
    return this.mouseButton;
  }

  setMouseButton(button: MouseButtonMode): void {
    this.mouseButton = button;
  }

  setViewMode(mode: ViewMode): void {
    this.viewMode = mode;
    this.host.onViewModeChanged?.(mode);
    if (mode === "display") {
      if (!this.canvasReadyEmitted) {
        this.canvasReadyEmitted = true;
        void this.host.emitDebugCallback?.(
          "gui:canvas-ready",
          "Display /dev/fb0 canvas activated"
        );
      }
      this.startLoop();
    } else {
      this.stopLoop();
    }
  }

  renderOnce(): boolean {
    const frame = this.host.getFrame();
    if (!frame) return false;
    this.drawFrameFn?.(frame);
    if (!this.hasDrawnFrame) {
      this.hasDrawnFrame = true;
      this.host.onDisplayActiveChanged?.(true, frame.width, frame.height);
    }
    return true;
  }

  handlePointer(
    type: "down" | "move" | "up",
    clientX: number,
    clientY: number,
    rect: RectLike
  ): { x: number; y: number } {
    const pos = scaleToEvdevCoords(clientX, clientY, rect);
    const evdev = this.host.getEvdev();
    if (evdev) {
      evdev.moveTo(pos.x, pos.y);
      const btn = this.mouseButton === "right" ? EVDEV_BTN_RIGHT : EVDEV_BTN_LEFT;
      if (type === "down") evdev.tabletButton(btn, true);
      if (type === "up") evdev.tabletButton(btn, false);
    }
    return pos;
  }

  handleKey(linuxKeyCode: number, down: boolean): boolean {
    const evdev = this.host.getEvdev();
    if (!evdev) return false;
    return evdev.key(linuxKeyCode, down);
  }

  startLoop(): void {
    if (this.rafId !== null || typeof requestAnimationFrame === "undefined") return;
    const tick = () => {
      if (this.viewMode !== "display") {
        this.rafId = null;
        return;
      }
      this.renderOnce();
      this.rafId = requestAnimationFrame(tick);
    };
    this.rafId = requestAnimationFrame(tick);
  }

  stopLoop(): void {
    if (this.rafId !== null && typeof cancelAnimationFrame !== "undefined") {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
  }
}
