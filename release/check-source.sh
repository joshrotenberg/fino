#!/usr/bin/env bash
# Stop a release whose files are not the ones that release-build.yml tested.
# release-plz.yml runs this on the pushed commit, before anything is published.
# A commit that does not come from a release pull request passes: release-plz
# publishes nothing for it. It is in shell because that job has no `fino` to run.
set -euo pipefail

repo=repos/$GITHUB_REPOSITORY
commit=$(git rev-parse HEAD)

built() {
  local runs
  runs=$(gh api "$repo/actions/workflows/release-build.yml/runs?head_sha=$1&status=success" \
    --jq '[.workflow_runs[] | select(.display_title == "Release build")] | length')
  test "$runs" -gt 0
}

# The same test that release-plz uses to recognize its pull request.
pull=$(gh api "$repo/commits/$commit/pulls" \
  --jq '[.[] | select(.head.ref | startswith("release-plz-"))][0] // empty | "\(.number) \(.head.sha)"')
if test -z "$pull"; then
  echo "$commit does not come from a release pull request"
  exit 0
fi
read -r number head <<< "$pull"

git fetch --quiet origin "refs/pull/$number/head"
echo "pull request $number: commit $head, tree $(git rev-parse "$head^{tree}")"
echo "merged:          commit $commit, tree $(git rev-parse "$commit^{tree}")"
if built "$commit"; then
  echo "release-build.yml passed on the merged commit"
elif test "$(git rev-parse "$head^{tree}")" = "$(git rev-parse "$commit^{tree}")" && built "$head"; then
  echo "release-build.yml passed on the same files in the pull request"
else
  echo "::error::release-build.yml has not passed on these files. Nothing was published. See release/README.md."
  exit 1
fi
