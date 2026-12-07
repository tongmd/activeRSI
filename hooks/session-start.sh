#!/bin/sh
[ "${ACTIVERSI_SESSION_HINT:-}" = 1 ] || exit 0
command -v activersi >/dev/null 2>&1 || exit 0
if [ -f "${ACTIVERSI_WORKSPACE:-.active-rsi/workspace}/harness/AGENT.md" ]; then
    printf '%s\n' 'activeRSI workspace detected. Use activersi status or the active harness MCP resource when needed.'
fi
exit 0
