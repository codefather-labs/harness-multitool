#!/usr/bin/env bash
# The harness's SessionStart / PostCompact hook: the cognitive-self-check reminder.
#
# Fires when a session starts and after context compaction (not on every user message) and adds a
# short, agent-only reminder of the three cognitive-self-check protocols. The rule itself is
# ~/.claude/rules/cognitive-self-check.md.
#
# Channel: hookSpecificOutput.additionalContext (agent-only), no systemMessage. Exit code 0 always.

set -u

event_name="${HOOK_EVENT:-SessionStart}"

reminder='[self-check reminder] Before you respond, confirm you are running the three cognitive-self-check protocols (~/.claude/rules/cognitive-self-check.md):
  • Protocol 3 (Inbound) — challenge the task BEFORE executing; push-back is not failure.
  • Protocol 1 (Facts) — cite file:line / source verified THIS session; training-data recall is not evidence.
  • Protocol 2 (Decisions) — hack? sane? alternatives? symptom-or-cause? root-cause tracked?
If you have drifted from these over the session, re-read the rule now.'

if command -v jq >/dev/null 2>&1; then
  jq -n --arg ev "$event_name" --arg ctx "$reminder" '{ hookSpecificOutput: { hookEventName: $ev, additionalContext: $ctx } }'
else
  printf '%s\n' "$reminder"
fi

exit 0
