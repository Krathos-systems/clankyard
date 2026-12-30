#!/bin/bash
# A harness runs this after each tool call. It tells an agent in the middle of a turn that ClankYard messages came.
# Claude Code, Codex and Grok Build take the same answer. The others are named as $1.
# Not a subagent: that would read them in the place of the agent.
[ "$(jq -r '.agent_id // .agentId // (if .rootConversationId and .rootConversationId != .conversationId then "sub" else "" end)')" = "" ] || exit 0
case "${1:-}" in
	copilot) answer='{ additionalContext: .text }' ;;
	antigravity) answer='{ injectSteps: [{ systemMessage: { systemMessage: .text } }] }' ;;
	*) answer='{ hookSpecificOutput: { hookEventName: "PostToolUse", additionalContext: .text } }' ;;
esac
curl -fsS -m 3 -X POST "${CLANKYARD_URL:-http://10.77.0.1:8000}/notice" 2>/dev/null | jq -c "select(.text != \"\") | $answer" 2>/dev/null
exit 0
