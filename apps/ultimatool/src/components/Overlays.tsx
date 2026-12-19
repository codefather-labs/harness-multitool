import { useState } from "react";
import {
  CheckCircle2,
  Lock,
  LogOut,
  MessageSquare,
  Send,
  ShieldAlert,
  Trash2,
  Users,
  X,
  XCircle,
} from "lucide-react";

export type OverlayKind = "none" | "permission" | "leave" | "plan-ask" | "chat-edit" | "room";

const LEAVE_OPTIONS = [
  { id: "stop", title: "Stop the agent", desc: "Every active run stops immediately." },
  { id: "finish-command", title: "Let current command finish", desc: "Ends after the current tool call completes." },
  { id: "finish-work", title: "Let it finish its work", desc: "Continues until the agent finishes its turn, then exits." },
  { id: "keep", title: "Keep it running in daemon", desc: "Stays alive in multitool-daemon for Telegram & callbacks." },
];

interface Props {
  active: OverlayKind;
  onClose: () => void;
  onDecision: (summary: string) => void;
}

export function Overlays({ active, onClose, onDecision }: Props) {
  const [leaveChoice, setLeaveChoice] = useState("keep");
  const [rememberLeave, setRememberLeave] = useState(true);
  const [planReply, setPlanReply] = useState("");
  const [deletedTurns, setDeletedTurns] = useState<number[]>([2]);
  const [roomDraft, setRoomDraft] = useState("");
  const [roomLog, setRoomLog] = useState([
    { from: "multitool-arch", text: "Let's align on Tauri v2 IPC commands and Dark/Light theme tokens." },
    { from: "reviewer", text: "Verified zero duplicated logic: all commands delegate to crates/desktop-bridge." },
    { from: "builder", text: "Native Project Dashboard Kanban & Knowledge Graph are green in Vitest." },
  ]);

  if (active === "none") return null;

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" data-testid={`overlay-${active}`}>
      {active === "permission" && (
        <div className="modal-panel">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <strong style={{ display: "inline-flex", alignItems: "center", gap: 8, fontSize: 15 }}>
              <ShieldAlert size={17} color="var(--accent-amber)" /> Permission Required · hook_create
            </strong>
            <span className="pill amber">
              <Lock size={11} /> Safety Lock
            </span>
          </div>
          <div className="card" style={{ background: "var(--bg-elevated)", fontSize: 12.5, display: "flex", flexDirection: "column", gap: 6 }}>
            <div><strong>Action:</strong> Create pre-message hook <span className="mono">captain-greeting</span> (project scope)</div>
            <div><strong>Workdir:</strong> <span className="mono">/projects/vladcraft-multitool</span></div>
            <div><strong>Policy:</strong> <span className="mono">WritePath(.harness/message_hooks.json)</span></div>
          </div>
          <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
            <button className="danger" onClick={() => { onDecision("Denied hook_create"); onClose(); }}>
              <XCircle size={13} /> Deny
            </button>
            <button onClick={() => { onDecision("Allowed Always: hook_create"); onClose(); }}>
              Always Allow
            </button>
            <button className="emerald" onClick={() => { onDecision("Allowed Once: hook_create"); onClose(); }}>
              <CheckCircle2 size={13} /> Allow Once
            </button>
          </div>
        </div>
      )}

      {active === "leave" && (
        <div className="modal-panel">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <strong style={{ display: "inline-flex", alignItems: "center", gap: 8, fontSize: 15 }}>
              <LogOut size={16} color="var(--accent-amber)" /> How should Harness Ultimatool leave?
            </strong>
            <button aria-label="Close overlay" onClick={onClose} style={{ padding: "3px 6px" }}><X size={13} /></button>
          </div>
          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            {LEAVE_OPTIONS.map((opt) => (
              <label
                key={opt.id}
                className="card"
                style={{
                  padding: "10px 12px",
                  cursor: "pointer",
                  display: "flex",
                  alignItems: "flex-start",
                  gap: 10,
                  borderColor: leaveChoice === opt.id ? "var(--accent-amber)" : "var(--border-subtle)",
                  background: leaveChoice === opt.id ? "var(--accent-amber-soft)" : "var(--bg-elevated)",
                }}
              >
                <input
                  type="radio"
                  name="leave-mode"
                  checked={leaveChoice === opt.id}
                  onChange={() => setLeaveChoice(opt.id)}
                />
                <div>
                  <div style={{ fontWeight: 600 }}>{opt.title}</div>
                  <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>{opt.desc}</div>
                </div>
              </label>
            ))}
          </div>
          <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5 }}>
            <input type="checkbox" checked={rememberLeave} onChange={(e) => setRememberLeave(e.target.checked)} />
            Remember my choice and do not ask again
          </label>
          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
            <button onClick={onClose}>Cancel</button>
            <button className="primary" onClick={() => { onDecision(`Leave mode: ${leaveChoice}`); onClose(); }}>
              Leave
            </button>
          </div>
        </div>
      )}

      {active === "plan-ask" && (
        <div className="modal-panel">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <strong style={{ fontSize: 15 }}>Plan Approval · CON-243 (Flowchart #311)</strong>
            <span className="pill amber">Planning Pipeline</span>
          </div>
          <div className="card" style={{ background: "var(--bg-elevated)", fontSize: 12.5 }}>
            <div>✓ U1 · Pure-Rust desktop-bridge + Tauri v2 scaffold</div>
            <div>✓ U2 · Dark/Light/System themes + Workspace</div>
            <div>✓ U3 · Built-In Native Project Dashboard + Knowledge Graph</div>
            <div>● U4 · Overlays, Notifications & 16-Section Settings</div>
            <div>○ U5 · Release CI (.dmg / .msi / .AppImage) & Docs</div>
          </div>
          <input
            aria-label="Custom plan note"
            placeholder="Optional note or custom instruction…"
            value={planReply}
            onChange={(e) => setPlanReply(e.target.value)}
          />
          <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
            <button className="danger" onClick={() => { onDecision("Plan rejected"); onClose(); }}>
              Reject
            </button>
            <button onClick={() => { onDecision("Plan approved (Always for Session)"); onClose(); }}>
              Always for Session
            </button>
            <button className="emerald" onClick={() => { onDecision(`Plan approved${planReply ? `: ${planReply}` : ""}`); onClose(); }}>
              <CheckCircle2 size={13} /> Approve
            </button>
          </div>
        </div>
      )}

      {active === "chat-edit" && (
        <div className="modal-panel" style={{ maxWidth: 660 }}>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <strong style={{ display: "inline-flex", alignItems: "center", gap: 8, fontSize: 15 }}>
              <MessageSquare size={15} color="var(--accent-amber)" /> Chat Editor · orchestrator-3 (CON-189)
            </strong>
            <span className="pill crimson">{deletedTurns.length} marked for deletion</span>
          </div>
          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            {[
              { id: 1, label: "User · 14:40", text: "Implement CON-241 failover mesh and CLI primitives." },
              { id: 2, label: "Tool · 14:42", text: "Stale intermediate debug output (mark to prune)." },
              { id: 3, label: "Compaction · 42k tokens", text: "Compacted conversation checkpoint boundary." },
              { id: 4, label: "Assistant · 14:55", text: "CON-241 verified 34/34 and published as v0.1.1." },
            ].map((turn) => {
              const marked = deletedTurns.includes(turn.id);
              return (
                <div
                  key={turn.id}
                  className="card"
                  style={{
                    padding: "8px 10px",
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    borderColor: marked ? "var(--accent-crimson)" : "var(--border-subtle)",
                    opacity: marked ? 0.65 : 1,
                    textDecoration: marked ? "line-through" : "none",
                  }}
                >
                  <div>
                    <div className="mono" style={{ fontSize: 11, color: "var(--text-muted)" }}>{turn.label}</div>
                    <div style={{ fontSize: 12.5 }}>{turn.text}</div>
                  </div>
                  <button
                    aria-label={`Toggle delete turn ${turn.id}`}
                    className={marked ? "danger" : ""}
                    onClick={() =>
                      setDeletedTurns((prev) =>
                        prev.includes(turn.id) ? prev.filter((x) => x !== turn.id) : [...prev, turn.id]
                      )
                    }
                  >
                    <Trash2 size={12} /> {marked ? "Keep" : "Delete"}
                  </button>
                </div>
              );
            })}
          </div>
          <div style={{ fontSize: 12, color: "var(--text-muted)" }}>
            Saving creates a clean copy without modifying the original conversation log.
          </div>
          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
            <button onClick={onClose}>Close</button>
            <button className="primary" onClick={() => { onDecision(`Saved edited copy (pruned ${deletedTurns.length} turn(s))`); onClose(); }}>
              Save Copy
            </button>
          </div>
        </div>
      )}

      {active === "room" && (
        <div className="modal-panel" style={{ maxWidth: 660 }}>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <strong style={{ display: "inline-flex", alignItems: "center", gap: 8, fontSize: 15 }}>
              <Users size={16} color="var(--accent-cyan)" /> Orchestra Room (R) · Architecture Brainstorm
            </strong>
            <button aria-label="Close overlay" onClick={onClose} style={{ padding: "3px 6px" }}><X size={13} /></button>
          </div>
          <div style={{ display: "flex", flexDirection: "column", gap: 8, maxHeight: 260, overflowY: "auto" }}>
            {roomLog.map((m, idx) => (
              <div key={idx} className="card" style={{ padding: "8px 10px", background: "var(--bg-elevated)" }}>
                <div className="mono" style={{ fontSize: 11.5, fontWeight: 700, color: "var(--accent-cyan)" }}>@{m.from}</div>
                <div style={{ fontSize: 12.5 }}>{m.text}</div>
              </div>
            ))}
          </div>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (!roomDraft.trim()) return;
              setRoomLog((prev) => [...prev, { from: "owner", text: roomDraft.trim() }]);
              setRoomDraft("");
            }}
            style={{ display: "flex", gap: 8 }}
          >
            <input
              aria-label="Room message"
              placeholder="Post to all agents in the room…"
              value={roomDraft}
              onChange={(e) => setRoomDraft(e.target.value)}
              style={{ flex: 1 }}
            />
            <button type="submit" className="primary"><Send size={13} /> Post</button>
          </form>
        </div>
      )}
    </div>
  );
}
