#!/usr/bin/env bash
# Re-record codebase-memory-mcp response fixtures from YOUR installed binary.
#
# Runs read-only tools only (list_projects, index_status, search_graph,
# trace_path) against a project you already indexed with codebase-memory-mcp.
# Output goes to a new directory for review; nothing in the repository is
# overwritten. Responses contain your local paths and code names: review and
# anonymize them before copying any into
# crates/barnhouse-knowledge/fixtures/codebase-memory/.
#
# Usage: scripts/record-cbm-fixtures.sh <project> <search-text> <function-qn> [command]
set -euo pipefail
project="${1:?codebase-memory project name required (see: codebase-memory-mcp cli list_projects)}"
query="${2:?search text required}"
function_qn="${3:?qualified function name for trace_path required}"
cbm="${4:-codebase-memory-mcp}"
out="$(mktemp -d "${TMPDIR:-/tmp}/cbm-fixtures.XXXXXX")"

json_str() { python3 -c 'import json,sys; print(json.dumps(sys.argv[1]))' "$1"; }
call() { # <tool> <file-stem> <json-args>
  printf '%s' "$3" > "$out/$2.args.json"
  "$cbm" cli --quiet --json "$1" --args-file "$out/$2.args.json" > "$out/$2.json" || true
  rm -f "$out/$2.args.json"
}

"$cbm" --version > "$out/version.txt"
p=$(json_str "$project")
call list_projects list_projects '{"format":"json","limit":500,"offset":0}'
call index_status index_status "{\"project\":$p,\"verbose\":true,\"format\":\"json\"}"
call search_graph search_graph "{\"project\":$p,\"query\":$(json_str "$query"),\"limit\":10,\"format\":\"json\"}"
last="${function_qn##*.}"
call search_graph search_graph_lookup "{\"project\":$p,\"name_pattern\":$(json_str "^${last}\$"),\"limit\":50,\"format\":\"json\"}"
call trace_path trace_path "{\"project\":$p,\"function_name\":$(json_str "$function_qn"),\"direction\":\"both\",\"depth\":2,\"limit\":20,\"include_evidence\":true,\"format\":\"json\"}"
echo "recorded $(cat "$out/version.txt") responses in $out"
