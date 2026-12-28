export interface NetConnectionEventsLike {
  onConnect(): void;
  onData(data: Uint8Array): void;
  onEnd(): void;
  onDrain(): void;
  onClose(error: Error | null): void;
}

export interface NetConnectionLike {
  write(data: Uint8Array): void;
  end(): void;
  destroy(): void;
  pause(): void;
  resume(): void;
  readonly buffered: number;
}

export interface NetBackendLike {
  connect(addr: { host: string; port: number }, ev: NetConnectionEventsLike): NetConnectionLike;
  lookup(name: string): Promise<string[]>;
}

export interface WebSocketLike {
  binaryType: string;
  readyState: number;
  readonly bufferedAmount: number;
  onopen: (() => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  onerror: (() => void) | null;
  onclose: (() => void) | null;
  send(data: Uint8Array | ArrayBuffer): void;
  close(): void;
}

export interface AndroidNetDeps {
  fetchImpl?: typeof fetch;
  createWebSocket?: (url: string) => WebSocketLike;
}

export function createAndroidNetBackend(
  baseUrl: string,
  deps: AndroidNetDeps = {}
): NetBackendLike {
  const normalizedBase = baseUrl.replace(/\/+$/, "");
  const wsBase = normalizedBase.replace(/^http/i, "ws");
  const fetchFn = deps.fetchImpl ?? globalThis.fetch.bind(globalThis);
  const wsFactory =
    deps.createWebSocket ??
    ((url: string) => new WebSocket(url) as unknown as WebSocketLike);

  return {
    async lookup(name: string): Promise<string[]> {
      const res = await fetchFn(`${normalizedBase}/dns?name=${encodeURIComponent(name)}`);
      if (!res.ok) return [];
      const data = (await res.json()) as unknown;
      return Array.isArray(data) ? data.filter((x): x is string => typeof x === "string") : [];
    },

    connect(addr, ev): NetConnectionLike {
      const url = `${wsBase}/tcp?host=${encodeURIComponent(addr.host)}&port=${addr.port}`;
      const ws = wsFactory(url);
      ws.binaryType = "arraybuffer";

      let opened = false;
      let closed = false;
      let paused = false;
      const pendingWrites: Uint8Array[] = [];
      const pausedReads: Uint8Array[] = [];

      let drainTimer: ReturnType<typeof setTimeout> | null = null;
      const scheduleDrain = () => {
        if (closed || drainTimer !== null) return;
        const HIGH_WATER = 128 * 1024;
        const LOW_WATER = 32 * 1024;
        if ((ws.bufferedAmount ?? 0) < HIGH_WATER) {
          ev.onDrain();
          return;
        }
        drainTimer = setTimeout(() => {
          drainTimer = null;
          if (closed) return;
          if ((ws.bufferedAmount ?? 0) < LOW_WATER) {
            ev.onDrain();
          } else {
            scheduleDrain();
          }
        }, 10);
      };

      const finish = (err: Error | null) => {
        if (closed) return;
        closed = true;
        if (drainTimer !== null) {
          clearTimeout(drainTimer);
          drainTimer = null;
        }
        if (!err) ev.onEnd();
        ev.onClose(err);
      };

      ws.onopen = () => {
        if (closed) return;
        opened = true;
        while (pendingWrites.length > 0) {
          const chunk = pendingWrites.shift()!;
          ws.send(chunk);
        }
        ev.onConnect();
        ev.onDrain();
      };

      ws.onmessage = (msg) => {
        if (closed) return;
        const chunk =
          msg.data instanceof ArrayBuffer
            ? new Uint8Array(msg.data)
            : msg.data instanceof Uint8Array
              ? msg.data
              : new TextEncoder().encode(String(msg.data));
        if (paused) {
          pausedReads.push(chunk);
        } else {
          ev.onData(chunk);
        }
      };

      ws.onerror = () => {
        finish(new Error(`TCP relay error for ${addr.host}:${addr.port}`));
      };

      ws.onclose = () => {
        finish(null);
      };

      return {
        get buffered() {
          const queued = pendingWrites.reduce((acc, b) => acc + b.byteLength, 0);
          return queued + (ws.bufferedAmount ?? 0);
        },
        write(data: Uint8Array) {
          if (closed) return;
          const copy = new Uint8Array(data);
          if (!opened) {
            pendingWrites.push(copy);
          } else {
            ws.send(copy);
            scheduleDrain();
          }
        },
        end() {
          if (closed) return;
          ws.close();
        },
        destroy() {
          closed = true;
          try {
            ws.close();
          } catch {
            // ignore
          }
        },
        pause() {
          paused = true;
        },
        resume() {
          paused = false;
          while (!paused && !closed && pausedReads.length > 0) {
            ev.onData(pausedReads.shift()!);
          }
        }
      };
    }
  };
}
