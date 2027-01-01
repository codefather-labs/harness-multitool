import { useEffect, useMemo, useState } from "react";
import QRCode from "qrcode";
import { Copy, Globe, QrCode, RefreshCw, Smartphone } from "lucide-react";
import { daemonNgrokOp, daemonPairInfo, type DaemonPairInfo } from "../lib/ipc";

function buildPairUri(name: string, url: string, token: string): string {
  return `ultimatool://pair?name=${encodeURIComponent(name)}&url=${encodeURIComponent(url)}&token=${encodeURIComponent(token)}`;
}

export function MobileQrSettings({ dataDir }: { dataDir?: string }) {
  const [info, setInfo] = useState<DaemonPairInfo | null>(null);
  const [loading, setLoading] = useState(false);
  const [busyNgrok, setBusyNgrok] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [authtoken, setAuthtoken] = useState("");
  const [customUrl, setCustomUrl] = useState("");
  const [copied, setCopied] = useState(false);
  const [svgMarkup, setSvgMarkup] = useState<string>("");

  const loadInfo = async () => {
    setLoading(true);
    setError(null);
    try {
      const res = await daemonPairInfo(dataDir);
      setInfo(res);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadInfo();
  }, [dataDir]);

  const effectiveUrl = useMemo(() => {
    const override = customUrl.trim();
    if (override) return override;
    return info?.public_url || info?.preferred_url || info?.lan_url || "";
  }, [customUrl, info]);

  const effectiveUri = useMemo(() => {
    if (!info) return "";
    if (customUrl.trim()) {
      return buildPairUri(info.name, customUrl.trim(), info.token);
    }
    return info.pair_uri || buildPairUri(info.name, effectiveUrl, info.token);
  }, [info, customUrl, effectiveUrl]);

  useEffect(() => {
    if (!effectiveUri) {
      setSvgMarkup("");
      return;
    }
    let cancelled = false;
    QRCode.toString(effectiveUri, { type: "svg", margin: 1, width: 196 })
      .then((svg) => {
        if (!cancelled) setSvgMarkup(svg);
      })
      .catch(() => {
        if (!cancelled) setSvgMarkup("");
      });
    return () => {
      cancelled = true;
    };
  }, [effectiveUri]);

  const runNgrok = async (op: "ngrok_install" | "ngrok_start" | "ngrok_stop") => {
    setBusyNgrok(true);
    setError(null);
    try {
      await daemonNgrokOp(op, { dataDir, authtoken: authtoken.trim() || undefined });
      await loadInfo();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusyNgrok(false);
    }
  };

  const handleCopy = async () => {
    if (!effectiveUri) return;
    try {
      await navigator.clipboard.writeText(effectiveUri);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      // ignore clipboard restrictions in tests
    }
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div className="card" style={{ padding: 18 }}>
        <div className="settings-card-header" style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12 }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <QrCode size={16} />
            <strong>Mobile QR Pairing (Android Ultimatool)</strong>
          </div>
          <button type="button" className="btn-secondary" onClick={() => void loadInfo()} disabled={loading}>
            <RefreshCw size={13} /> Refresh
          </button>
        </div>
        <p style={{ fontSize: 12.5, opacity: 0.78, margin: "6px 0 12px" }}>
          Scan this QR code from Android Ultimatool (Daemons → Scan QR) to pair directly with this machine&apos;s daemon.
          When an ngrok public tunnel is active, the QR code automatically encodes your public ngrok HTTPS domain.
        </p>

        {error && (
          <div style={{ color: "#f87171", fontSize: 12.5, marginBottom: 10 }}>
            {error}
          </div>
        )}

        <div style={{ display: "flex", gap: 20, flexWrap: "wrap", alignItems: "flex-start" }}>
          <div
            style={{
              width: 224,
              height: 224,
              boxSizing: "border-box",
              overflow: "hidden",
              flexShrink: 0,
              background: "#ffffff",
              borderRadius: 12,
              padding: 10,
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              border: "1px solid var(--border-subtle, #242933)",
            }}
          >
            {svgMarkup ? (
              <div
                aria-label="Daemon Pairing QR Code"
                dangerouslySetInnerHTML={{ __html: svgMarkup }}
                style={{ width: 196, height: 196, maxWidth: "100%", maxHeight: "100%", display: "flex", alignItems: "center", justifyContent: "center", lineHeight: 0 }}
              />
            ) : (
              <span style={{ color: "#64748b", fontSize: 12 }}>
                {loading ? "Loading QR…" : "Daemon offline"}
              </span>
            )}
          </div>

          <div style={{ flex: 1, minWidth: 240, display: "flex", flexDirection: "column", gap: 10 }}>
            <div style={{ fontSize: 12.5 }}>
              <strong>Host:</strong> {info?.name ?? "—"} &nbsp;·&nbsp;
              <Smartphone size={13} style={{ verticalAlign: "middle" }} />{" "}
              <strong>{info?.connected_mobiles ?? 0}</strong> Android connected
            </div>
            <div style={{ fontSize: 12, fontFamily: "monospace", opacity: 0.85 }}>
              Active URL: {effectiveUrl || "—"}
            </div>
            <label style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
              <span>Custom / Public URL Override (optional)</span>
              <input
                type="text"
                value={customUrl}
                onChange={(e) => setCustomUrl(e.target.value)}
                placeholder={info?.public_url || info?.lan_url || "https://your-domain.ngrok-free.app"}
                className="settings-input"
              />
            </label>
            <div style={{ display: "flex", gap: 8 }}>
              <button type="button" className="btn-primary" onClick={() => void handleCopy()} disabled={!effectiveUri}>
                <Copy size={13} /> {copied ? "Copied URI!" : "Copy Pairing URI"}
              </button>
            </div>
          </div>
        </div>
      </div>

      <div className="card" style={{ padding: 18 }}>
        <div className="settings-card-header" style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <Globe size={16} />
          <strong>Built-In ngrok Public Tunnel (Worldwide Access)</strong>
        </div>
        <p style={{ fontSize: 12.5, opacity: 0.78, margin: "6px 0 12px" }}>
          Install ngrok v3 locally (no sudo) and expose this daemon&apos;s port over HTTPS so Android Ultimatool can connect from anywhere in the world.
        </p>
        <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
          <div style={{ fontSize: 12.5 }}>
            Status:{" "}
            <strong style={{ color: info?.ngrok?.running ? "#34d399" : "#94a3b8" }}>
              {info?.ngrok?.running
                ? `Running (${info?.ngrok?.public_url ?? "connecting…"})`
                : info?.ngrok?.installed
                  ? "Installed (stopped)"
                  : "Not installed"}
            </strong>
          </div>
          <label style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
            <span>ngrok Authtoken (from dashboard.ngrok.com, saved once)</span>
            <input
              type="password"
              value={authtoken}
              onChange={(e) => setAuthtoken(e.target.value)}
              placeholder="2abc... (optional if already configured)"
              className="settings-input"
            />
          </label>
          <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
            {!info?.ngrok?.installed && (
              <button type="button" className="btn-secondary" onClick={() => void runNgrok("ngrok_install")} disabled={busyNgrok}>
                {busyNgrok ? "Installing…" : "Install ngrok"}
              </button>
            )}
            {!info?.ngrok?.running ? (
              <button type="button" className="btn-primary" onClick={() => void runNgrok("ngrok_start")} disabled={busyNgrok}>
                {busyNgrok ? "Starting…" : "Start ngrok Tunnel"}
              </button>
            ) : (
              <button type="button" className="btn-secondary" onClick={() => void runNgrok("ngrok_stop")} disabled={busyNgrok}>
                Stop ngrok Tunnel
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
