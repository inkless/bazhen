#!/bin/sh
# Labels each link to a GitHub pull request with how it stands, for a program named `links`
# (README, "What a task's links show"). Needs jq, and gh, logged in. A link to anything else gets no
# answer, so it stays as it is.

# The first line that fits names the label and its tone. The newest run of each check counts. GitHub
# doesn't say why a pull request is BLOCKED: a check that hasn't started, or a rule of the repository.
says=$(
  cat <<'END'
  .[0] as $link | .[1]
  | (.statusCheckRollup // [] | group_by([.workflowName, .name // .context])
    | map(max_by(.startedAt // ""))) as $checks
  | any($checks[]; (.conclusion // .state // "") | IN("FAILURE", "ERROR", "TIMED_OUT",
      "CANCELLED", "ACTION_REQUIRED", "STARTUP_FAILURE")) as $failed
  | any($checks[]; (.status // "COMPLETED") != "COMPLETED"
      or ((.state // "") | IN("PENDING", "EXPECTED"))) as $running
  | (if .state == "MERGED" then ["merged", "positive"]
    elif .state == "CLOSED" then ["closed", "neutral"]
    elif $failed then ["CI failing", "danger"]
    elif .mergeStateStatus | IN("DIRTY", "BEHIND") then ["needs a rebase", "caution"]
    elif .reviewDecision == "CHANGES_REQUESTED" then ["changes requested", "caution"]
    elif $running then ["CI running", "accent"]
    elif .isDraft then ["draft", "neutral"]
    elif .reviewDecision == "REVIEW_REQUIRED" then ["waits for review", "accent"]
    elif .mergeStateStatus == "BLOCKED" then ["can't merge yet", "accent"]
    elif .mergeStateStatus == "UNKNOWN" then empty
    else ["ready to merge", "attention"] end) as [$text, $tone]
  | { id: $link.id, name: "#\(.number)", labels: [{ $text, $tone }] }
END
)

failed=0
while read -r link; do
  address=$(printf '%s\n' "$link" | jq -r .address)
  case $address in
    https://github.com/*/*/pull/[0-9]*) ;;
    *) continue ;;
  esac
  pull=$(gh pr view "$address" </dev/null \
    --json number,state,isDraft,mergeStateStatus,reviewDecision,statusCheckRollup) || {
    failed=1
    continue
  }
  printf '%s\n%s\n' "$link" "$pull" | jq -cs "$says" || failed=1
done
exit "$failed"
