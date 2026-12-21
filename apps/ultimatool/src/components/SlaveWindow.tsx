import { useEffect, useRef, useState } from "react";
import { Bot, Loader2, X } from "lucide-react";
import {
  chatAttach,
  chatPollEvents,
  closeSlaveWindow,
  fetchProjectSessionMessages,
  getDefaultDataDir,
  type ChatMessage,
} from "../lib/ipc";
import { MarkdownMessage } from "./MarkdownMessage";
import { CallbackCard, HookCard, ToolCallCard } from "./ChatCards";

export interface SlaveWindowParams {
  nick: string;
  sessionId: string;
  projectRoot: string;
  adapter: string;
  model: string;
  taskId?: number;
}

export function SlaveWindow({ params }: { params: SlaveWindowParams }) {
  const [dataDir, setDataDir] = useState<string>("");
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [streamingText, setStreamingText] = useState<string>("");
  const [running, setRunning] = useState<boolean>(true);
  const tabIdRef = useRef<number>(9000 + Math.floor(Math.random() * 900));
  const seqRef = useRef<number>(0);

  useEffect(() => {
    void getDefaultDataDir().then(setDataDir);
  }, []);

  useEffect(() => {
    if (!dataDir || !params.projectRoot) return;
    let alive = true;
    const ctx = { data_dir: dataDir, root: params.projectRoot, session_id: params.sessionId || undefined };

    const init = async () => {
      if (params.sessionId) {
        const hist = await fetchProjectSessionMessages(ctx, params.sessionId);
        if (alive && hist.messages.length > 0) setMessages(hist.messages);
        await chatAttach(ctx, tabIdRef.current, params.sessionId);
      }
    };
    void init();

    const timer = setInterval(() => {
      void chatPollEvents(ctx, seqRef.current).then((res) => {
        if (!alive || !res) return;
        const events = res.events ?? [];
        const nowTime = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
        for (const env of events) {
          const seq = Number(env.seq ?? 0);
          if (seq > seqRef.current) seqRef.current = seq;
          const ev = (env.event ?? {}) as Record<string, unknown>;
          const kind = String(ev.type ?? ev.event ?? "");
          if (kind === "text_delta" && typeof ev.text === "string") {
            setRunning(true);
            setStreamingText((prev) => prev + String(ev.text));
          } else if (kind === "user_message" && typeof ev.text === "string") {
            setMessages((prev) => [
              ...prev,
              { id: `u-${seq}`, role: "user", time: nowTime, text: String(ev.text) },
            ]);
          } else if (kind === "turn_finished") {
            setRunning(false);
            setStreamingText((prev) => {
              if (prev.trim()) {
                setMessages((m) => [
                  ...m,
                  { id: `a-${seq}`, role: "assistant", time: nowTime, text: prev },
                ]);
              }
              return "";
            });
          } else if (kind === "model_tool_call") {
            const call = (ev.call as Record<string, unknown>) ?? {};
            const name = String(call.name ?? "tool");
            setMessages((prev) => [
              ...prev,
              {
                id: `t-${seq}`,
                role: "tool",
                time: nowTime,
                meta: name,
                input: JSON.stringify(call.input ?? {}, null, 2),
                status: "running",
                text: name,
              },
            ]);
          }
        }
      });
    }, 900);

    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [dataDir, params.projectRoot, params.sessionId]);

  return (
    <div className="app-shell" data-testid="slave-window-root">
      <header className="titlebar" style={{ justifyContent: "space-between" }}>
        <div className="titlebar-group">
          <Bot size={16} color="var(--accent-indigo-bright)" />
          <strong className="mono" style={{ fontSize: 13 }}>
            Slave @{params.nick}
          </strong>
          {params.adapter && <span className="pill">{params.adapter}</span>}
          {params.model && <span className="pill mono">{params.model}</span>}
          {params.taskId ? <span className="pill emerald mono">journal#{params.taskId}</span> : null}
        </div>
        <button
          type="button"
          className="danger"
          aria-label="Close slave window"
          onClick={() => void closeSlaveWindow(params.nick)}
          style={{ padding: "4px 10px", fontSize: 11.5 }}
        >
          <X size={12} /> Close Window
        </button>
      </header>

      <div
        className="dot-canvas"
        style={{ flex: 1, overflowY: "auto", padding: "18px 20px", display: "flex", flexDirection: "column", gap: 12 }}
      >
        <div className="chat-column" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
          {messages.length === 0 && !streamingText && (
            <div className="card" style={{ padding: 16, fontSize: 13, color: "var(--text-secondary)" }}>
              Attached to slave <strong className="mono">@{params.nick}</strong>
              {params.taskId ? ` on journal#${params.taskId}` : ""}. Waiting for live events…
            </div>
          )}
          {messages.map((msg) => {
            if (msg.role === "tool") {
              return <ToolCallCard key={msg.id} msg={msg} ctx={dataDir ? { data_dir: dataDir, root: params.projectRoot } : null} />;
            }
            if (msg.role === "hook") return <HookCard key={msg.id} msg={msg} />;
            if (msg.role === "callback") return <CallbackCard key={msg.id} msg={msg} />;
            return (
              <div key={msg.id} className="card" style={{ padding: "12px 16px" }}>
                <div style={{ fontSize: 11, color: "var(--text-muted)", marginBottom: 4 }}>
                  <strong>{msg.role === "user" ? "Task / Master" : `@${params.nick}`}</strong>
                </div>
                {msg.role === "assistant" ? (
                  <MarkdownMessage content={msg.text} />
                ) : (
                  <div style={{ whiteSpace: "pre-wrap", fontSize: 13 }}>{msg.text}</div>
                )}
              </div>
            );
          })}
          {streamingText && (
            <div className="card" style={{ padding: "12px 16px", borderColor: "var(--accent-indigo-border)" }}>
              <MarkdownMessage content={streamingText} />
            </div>
          )}
          {running && (
            <div className="activity-bar">
              <Loader2 size={13} className="spin" color="var(--accent-indigo-bright)" />
              <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                Slave @{params.nick} working…
              </span>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
