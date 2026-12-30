#!/bin/sh
# `scripts/release-publish.sh look|publish`, in the run of a release's tag: sees that the release on GitHub
# has exactly the files of $SUMS, a SHA256SUMS, and that its tag is still on the commit they were built
# from. `publish` then publishes the draft, marked as $MARK says. Made again, it passes over what is done.
set -eu
what=${1:?look or publish}
tag=$GITHUB_REF_NAME
repository=repos/$GITHUB_REPOSITORY

on=$(gh api "$repository/commits/$tag" --jq .sha)
[ "$on" = "$GITHUB_SHA" ] || { echo "$tag is on $on now, and this was built from $GITHUB_SHA" >&2; exit 1; }

there=$(gh api --paginate "$repository/releases?per_page=100" --jq '.[]
  | select(.tag_name == env.GITHUB_REF_NAME)
  | "is \(.id) \(.draft)", (.assets[] | "\(.digest | ltrimstr("sha256:"))  \(.name)")' | sort)
own=$(echo "$SUMS" | sha256sum | cut -d ' ' -f 1)
wanted=$(printf '%s\n%s  SHA256SUMS\n' "$SUMS" "$own" | sort)
files=$(echo "$there" | sed '/^is /d')
if [ "$files" != "$wanted" ]; then
  printf '%s\n' "The release $tag has other files than were built. It has:" "$files" "and should have:" "$wanted" >&2
  exit 1
fi
echo "$tag has the files that were built, from $on."

release=$(echo "$there" | sed -n 's/^is //p')
case "$what:${release#* }" in
  look:*) ;;
  publish:false) echo "It is out." ;;
  publish:true)
    # npm's packages come before this, as a Bazhen may name them from here on, and crates.io's after.
    gh api --method PATCH "$repository/releases/${release% *}" --field draft=false \
      --field prerelease="$(echo "$MARK" | jq .prerelease)" \
      --raw-field make_latest="$(echo "$MARK" | jq .latest)" --jq .html_url
    ;;
  *) echo "usage: scripts/release-publish.sh look|publish" >&2; exit 2 ;;
esac
