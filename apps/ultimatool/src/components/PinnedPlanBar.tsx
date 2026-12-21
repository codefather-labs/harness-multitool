import { useState } from "react";
import { ArrowRight, ArrowUpRight, Check, ChevronDown, ChevronUp, Circle, GitBranch, X } from "lucide-react";
import type { ActivePlanData } from "../lib/ipc";

interface Props {
  plan: ActivePlanData;
  onOpenFlowcharts?: () => void;
  onDismiss?: () => void;
}

function compactLabel(text: string, max = 28): string {
  const cleaned = text.replace(/\s*\(#\d+\)\s*$/, "").trim();
  return cleaned.length > max ? `${cleaned.slice(0, max - 1)}…` : cleaned;
}

export function PinnedPlanBar({ plan, onOpenFlowcharts, onDismiss }: Props) {
  const [collapsed, setCollapsed] = useState(false);

  const nodes = plan.nodes.filter((n) => n.kind !== "topic");
  const isCompleted = plan.state === "done";
  const stepIndex = plan.step_index ?? 1;
  const stepTotal = plan.step_total ?? Math.max(1, nodes.filter((n) => n.kind !== "start" && n.kind !== "end").length);

  return (
    <div className="pinned-plan-bar" data-testid="pinned-plan-bar" data-plan-state={plan.state ?? "running"}>
      <div className="pinned-plan-head">
        <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
          <GitBranch size={13} color={isCompleted ? "var(--accent-emerald)" : "var(--accent-indigo-bright)"} style={{ flexShrink: 0 }} />
          <span className="mono" style={{ fontSize: 11, fontWeight: 700, letterSpacing: "0.04em", color: "var(--text-primary)" }}>
            {isCompleted ? "PLAN COMPLETED" : "DEBUG PIPELINE"}
          </span>
          <span style={{ color: "var(--text-muted)", fontSize: 11.5 }}>
            · Flowchart #{plan.map_id}
          </span>
          <span className="pill emerald" style={{ fontSize: 10, padding: "1px 7px" }}>
            {isCompleted
              ? `${stepTotal}/${stepTotal} done`
              : `Step ${stepIndex} of ${stepTotal} ${plan.state === "paused" ? "paused" : "active"}`}
          </span>
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
          {onOpenFlowcharts && (
            <button
              type="button"
              onClick={onOpenFlowcharts}
              style={{ padding: "2px 8px", fontSize: 11, borderRadius: 6 }}
            >
              <span>Open Full Canvas</span>
              <ArrowUpRight size={11.5} />
            </button>
          )}
          <button
            type="button"
            aria-label={collapsed ? "Expand active plan flowchart" : "Collapse active plan flowchart"}
            onClick={() => setCollapsed((v) => !v)}
            style={{ border: "none", background: "transparent", padding: 3, color: "var(--text-muted)" }}
          >
            {collapsed ? <ChevronDown size={13} /> : <ChevronUp size={13} />}
          </button>
          {onDismiss && (
            <button
              type="button"
              aria-label="Close pinned plan"
              data-testid="dismiss-pinned-plan"
              onClick={onDismiss}
              title="Close pinned plan"
              style={{ border: "none", background: "transparent", padding: 3, color: "var(--text-muted)" }}
            >
              <X size={13} />
            </button>
          )}
        </div>
      </div>

      {!collapsed && nodes.length > 0 && (
        <div className="pinned-plan-chain" role="list" aria-label={`Active plan flowchart #${plan.map_id}`}>
          {nodes.map((node, idx) => {
            const isStart = node.kind === "start";
            const isEnd = node.kind === "end";
            const isDone = isCompleted || node.state === "done" || isStart;
            const isActive = !isCompleted && (Boolean(node.active) || (plan.active_node_id != null && node.id === plan.active_node_id));

            const stateClass = isActive
              ? "active"
              : isDone && (!isEnd || isCompleted)
                ? "done"
                : "pending";

            return (
              <div key={node.id} style={{ display: "inline-flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                <div
                  role="listitem"
                  data-testid={`plan-node-${node.id}`}
                  data-active={isActive ? "true" : "false"}
                  className={`pinned-plan-node ${stateClass} ${isStart || isEnd ? "terminal" : ""}`}
                  title={node.text}
                >
                  {isActive && <span className="pinned-plan-active-badge">ACTIVE</span>}
                  {isActive ? (
                    <span className="pinned-plan-pulse" />
                  ) : isDone && (!isEnd || isCompleted) ? (
                    <Check size={11.5} color="var(--accent-emerald)" style={{ flexShrink: 0 }} />
                  ) : (
                    <Circle size={10} color="var(--text-muted)" style={{ flexShrink: 0 }} />
                  )}
                  <span className="pinned-plan-node-text">
                    {isStart ? "Start" : isEnd ? "Done" : compactLabel(node.text)}
                  </span>
                </div>
                {idx < nodes.length - 1 && (
                  <ArrowRight size={12} color="var(--text-muted)" style={{ flexShrink: 0, opacity: 0.7 }} />
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
