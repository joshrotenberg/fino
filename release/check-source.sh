#!/usr/bin/env bash
# Allow a release only when release-build.yml passed on exactly its files.
# release-plz.yml runs this on the pushed commit, before anything is published,
# and goes on only when it sets the output `release`. It is in shell because
# that job has no `fino` to run.
set -euo pipefail

repo=repos/$GITHUB_REPOSITORY
commit=$(git rev-parse HEAD)
tree=$(git rev-parse "$commit^{tree}")

# For a merge commit, release-plz publishes the head of the pull request instead.
if git rev-parse --quiet --verify "$commit^2" > /dev/null; then
  echo "::error::$commit is a merge commit. Nothing was published. Squash the release pull request."
  exit 1
fi

# The same test that release-plz uses to recognize its pull request.
pull=$(gh api "$repo/commits/$commit/pulls" \
  --jq '[.[] | select(.head.ref | startswith("release-plz-"))][0] // empty | "\(.number) \(.head.sha)"')
if test -z "$pull"; then
  echo "$commit does not come from a release pull request"
  exit 0
fi
read -r number head <<< "$pull"
echo "merged: commit $commit, tree $tree"

# A run on a pull request tests its head merged into the base branch. The name
# of the run has that commit. The second case is a run on the merged commit.
for sha in "$head" "$commit"; do
  tested=$(gh api "$repo/actions/workflows/release-build.yml/runs?head_sha=$sha&status=success" \
    --jq '.workflow_runs[].display_title | capture("^Release build of (?<sha>[0-9a-f]{40})$").sha')
  for built in $tested; do
    # GitHub can drop the commit that a pull request run tested.
    built_tree=$(gh api "$repo/git/commits/$built" --jq .tree.sha) || continue
    echo "built:  commit $built, tree $built_tree"
    if test "$built_tree" = "$tree"; then
      echo "release=true" >> "$GITHUB_OUTPUT"
      exit 0
    fi
  done
done
echo "::error::release-build.yml has not passed on the files that pull request $number merged. Nothing was published. See release/README.md."
exit 1
