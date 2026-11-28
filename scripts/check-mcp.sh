#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

port="${PORT:-3917}"
url="http://127.0.0.1:$port/mcp"
inspector=(npx -y @modelcontextprotocol/inspector@2.15.0 --cli "$url" --transport http)

if curl -s --max-time 2 -o /dev/null "http://127.0.0.1:$port/"; then
  echo "port $port is already in use, set PORT" >&2
  exit 1
fi

err=$(mktemp)
cargo build --quiet
RUST_LOG=warn "${CARGO_TARGET_DIR:-target}/debug/agentic-search" --addr "127.0.0.1:$port" &
pid=$!
trap 'kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null || true; rm -f "$err"' EXIT

curl -sf -o /dev/null --max-time 2 --retry-max-time 30 --retry 30 --retry-delay 1 --retry-connrefused "http://127.0.0.1:$port/categories"

out=$("${inspector[@]}" --method tools/list --strict 2>"$err") || { cat "$err" >&2; exit 1; }
if grep -Eq '[1-9][0-9]* (errors?|warnings?)' "$err"; then
  cat "$err" >&2
  echo "tools/list has schema portability issues" >&2
  exit 1
fi
jq -e '(["search_news","get_article","list_categories"] - [.tools[].name]) == []' <<<"$out" >/dev/null ||
  { echo "tools/list is missing a tool: $out" >&2; exit 1; }

out=$("${inspector[@]}" --method tools/call --tool-name search_news --tool-arg 'q=queen elizabeth')
jq -e '.isError == false and (.structuredContent.results | length) > 0' <<<"$out" >/dev/null ||
  { echo "search_news returned no results: $out" >&2; exit 1; }

echo "MCP check passed"
