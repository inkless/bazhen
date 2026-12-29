#!/bin/sh
# The commit this checkout is at, `-dirty` after it where a file git keeps is changed, for the builds
# that say it as part of their version. Nothing where there is no git, as in a source archive, which
# may lie within a repository of somebody else's.
cd "$(dirname "$0")/.." || exit 1
[ -e .git ] || exit 0
git describe --always --dirty --abbrev=9 --exclude='*' 2>/dev/null || exit 0
