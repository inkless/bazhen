#!/bin/sh
# Labels each link to a GitHub pull request with how it stands, for a plugin (bazhen docs plugins).
# Needs jq, and gh, logged in. A link to anything else gets no answer, so it stays as it is.

# The labels are the ones in $tones: they replace each other, and a link keeps any other label, and
# its name. The first line that fits names the label. The newest run of each check counts. GitHub doesn't
# say why a pull request is BLOCKED: a check that hasn't started, or a rule of the repository.
says=$(
  cat <<'END'
  { "merged": "positive", "closed": "neutral", "CI failing": "danger", "needs a rebase": "caution",
    "changes requested": "caution", "CI running": "accent", "draft": "neutral",
    "waits for review": "accent", "can't merge yet": "accent", "ready to merge": "attention"
  } as $tones
  | .[0] as $link | .[1]
  | (.statusCheckRollup // [] | group_by([.workflowName, .name // .context])
    | map(max_by(.startedAt // ""))) as $checks
  | any($checks[]; (.conclusion // .state // "") | IN("FAILURE", "ERROR", "TIMED_OUT",
      "CANCELLED", "ACTION_REQUIRED", "STARTUP_FAILURE")) as $failed
  | any($checks[]; (.status // "COMPLETED") != "COMPLETED"
      or ((.state // "") | IN("PENDING", "EXPECTED"))) as $running
  | (if .state == "MERGED" then "merged"
    elif .state == "CLOSED" then "closed"
    elif $failed then "CI failing"
    elif .mergeStateStatus | IN("DIRTY", "BEHIND") then "needs a rebase"
    elif .reviewDecision == "CHANGES_REQUESTED" then "changes requested"
    elif $running then "CI running"
    elif .isDraft then "draft"
    elif .reviewDecision == "REVIEW_REQUIRED" then "waits for review"
    elif .mergeStateStatus == "BLOCKED" then "can't merge yet"
    elif .mergeStateStatus == "UNKNOWN" then empty
    else "ready to merge" end) as $text
  | [$link.labels[]? | select(.text | in($tones) | not)] as $others
  | { id: $link.id, name: ($link.name // "#\(.number)"),
      labels: ([{ $text, tone: $tones[$text] }] + $others)[:10] }
END
)

failed=0
while read -r link; do
  address=$(printf '%s\n' "$link" | jq -r .address)
  case $address in
    https://github.com/*/*/pull/[0-9]*) ;;
    *) continue ;;
  esac
  # Merged is final, so GitHub isn't asked again. A closed one can be opened again, so it is.
  if printf '%s\n' "$link" | jq -e 'any(.labels[]?; .text == "merged")' >/dev/null; then
    printf '%s\n' "$link"
    continue
  fi
  pull=$(gh pr view "$address" </dev/null \
    --json number,state,isDraft,mergeStateStatus,reviewDecision,statusCheckRollup) || {
    failed=1
    continue
  }
  printf '%s\n%s\n' "$link" "$pull" | jq -cs "$says" || failed=1
done
exit "$failed"
