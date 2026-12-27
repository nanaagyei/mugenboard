#!/usr/bin/env bash
# Prints the version the next release gets, or nothing when there is nothing to release.
#
#   next-version.sh LAST BUMP < LABELS
#
# LAST is the last published release's tag (empty before the first one), BUMP is auto, patch, minor,
# or major, and LABELS are the labels of the pull requests merged since, one per line.
# Semantic versioning: breaking changes raise the first number, features (`enhancement`) the second,
# everything else the third. Before 1.0.0 a breaking change raises the second; choose major for 1.0.0.
set -euo pipefail
last=${1:-} bump=${2:-auto}
labels=$(cat)

# OpenBoard's last release when Mugen started from it was 0.2.0.
if [[ -z "$last" ]]; then echo 0.3.0; exit 0; fi
[[ "$last" =~ ^v([0-9]+)\.([0-9]+)\.([0-9]+)$ ]] || { echo "not a version tag: $last" >&2; exit 1; }
major=${BASH_REMATCH[1]} minor=${BASH_REMATCH[2]} patch=${BASH_REMATCH[3]}

if [[ "$bump" == auto ]]; then
  bump="patch"
  if grep -qx enhancement <<< "$labels"; then bump=minor; fi
  if grep -qx breaking <<< "$labels"; then
    if ((major > 0)); then bump=major; else bump=minor; fi
  fi
fi
case "$bump" in
  major) echo "$((major + 1)).0.0" ;;
  minor) echo "$major.$((minor + 1)).0" ;;
  patch) echo "$major.$minor.$((patch + 1))" ;;
  *) echo "unknown bump: $bump" >&2; exit 1 ;;
esac
