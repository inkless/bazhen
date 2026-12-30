#!/bin/sh
# `scripts/release-draft.sh <folder>`, in the run of a release's tag: makes the draft of the release out of
# the folder, where text.md is its text. A draft of it that is there, half made or refused, goes first.
set -eu
folder=${1:?a folder}
tag=$GITHUB_REF_NAME
releases=repos/$GITHUB_REPOSITORY/releases

on=$(gh api "repos/$GITHUB_REPOSITORY/commits/$tag" --jq .sha)
[ "$on" = "$GITHUB_SHA" ] || { echo "$tag is on $on now, and this was built from $GITHUB_SHA" >&2; exit 1; }

# A draft is found by no tag, only in the list.
gh api --paginate "$releases?per_page=100" \
  --jq '.[] | select(.tag_name == env.GITHUB_REF_NAME) | "\(.id) \(.draft)"' >"$folder/there"
while read -r id draft; do
  [ "$draft" = true ] || { echo "$tag is out already" >&2; exit 1; }
  gh api --method DELETE "$releases/$id"
done <"$folder/there"

set --
for name in $(echo "$SUMS" | sed 's/^[0-9a-f]*  //') SHA256SUMS; do
  set -- "$@" "$folder/$name"
done
gh release create "$tag" --repo "$GITHUB_REPOSITORY" --verify-tag --target "$GITHUB_SHA" --draft \
  --title "Bazhen ${tag#v}" --notes-file "$folder/text.md" "$@"
exec "$(dirname "$0")/release-publish.sh" look
