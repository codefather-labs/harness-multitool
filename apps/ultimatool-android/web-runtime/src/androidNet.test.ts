import { describe, expect, it } from "vitest";
import { createAndroidNetBackend, type WebSocketLike } from "./androidNet";

describe("createAndroidNetBackend", () => {
  it("resolves DNS via /dns and relays TCP binary frames over WebSocket", async () => {
    const sent: Uint8Array[] = [];
    let mockWs!: WebSocketLike;

    const backend = createAndroidNetBackend("http://127.0.0.1:45555", {
      fetchImpl: (async (url: string) => ({
        ok: true,
        json: async () => (url.includes("example.org") ? ["93.184.216.34"] : [])
      })) as unknown as typeof fetch,
      createWebSocket: () => {
        mockWs = {
          binaryType: "",
          readyState: 0,
          bufferedAmount: 0,
          onopen: null,
          onmessage: null,
          onerror: null,
          onclose: null,
          send(data) {
            sent.push(data instanceof Uint8Array ? data : new Uint8Array(data));
          },
          close() {
            this.onclose?.();
          }
        };
        return mockWs;
      }
    });

    const ips = await backend.lookup("example.org");
    expect(ips).toEqual(["93.184.216.34"]);

    let connected = false;
    const received: string[] = [];
    let closedCleanly = false;

    const conn = backend.connect(
      { host: "93.184.216.34", port: 80 },
      {
        onConnect: () => {
          connected = true;
        },
        onData: (b) => received.push(new TextDecoder().decode(b)),
        onEnd: () => {},
        onDrain: () => {},
        onClose: (err) => {
          closedCleanly = err === null;
        }
      }
    );

    // Queue write before socket opens
    conn.write(new TextEncoder().encode("GET / HTTP/1.0\r\n\r\n"));
    expect(conn.buffered).toBeGreaterThan(0);

    mockWs.onopen?.();
    expect(connected).toBe(true);
    expect(sent.length).toBe(1);

    // Pause / resume buffering
    conn.pause();
    mockWs.onmessage?.({ data: new TextEncoder().encode("HTTP/1.0 200 OK").buffer });
    expect(received).toEqual([]);
    conn.resume();
    expect(received).toEqual(["HTTP/1.0 200 OK"]);

    conn.end();
    expect(closedCleanly).toBe(true);
  });
});
