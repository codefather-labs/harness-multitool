#!/usr/bin/env bash
# Computes the next clean SemVer patch release version (CON-193 amended, journal#2758):
# starting from 0.1.0, each new release increments the patch number: 0.1.1, 0.1.2, ...
#
# Reads git tags in the current repository (ignoring legacy v*-dev+* tags).
# Outputs KEY=VALUE lines suitable for $GITHUB_OUTPUT:
#   version=<MAJOR.MINOR.PATCH>
#   sha=<HEAD commit sha>
#   released=<true|false>
set -euo pipefail

sha="$(git rev-parse HEAD)"

# Determine base MAJOR.MINOR from Cargo.toml (default 0.1).
base="0.1"
if [ -f Cargo.toml ]; then
  raw="$(sed -n 's/^version = "\([0-9][0-9]*\.[0-9][0-9]*\)\..*"/\1/p' Cargo.toml | head -n 1)"
  if [ -n "$raw" ]; then
    base="$raw"
  fi
fi
major="${base%%.*}"
minor="${base#*.}"

# If HEAD already has a clean vMAJOR.MINOR.PATCH tag, do not release it again.
existing_head=""
while IFS= read -r tag; do
  if [[ "$tag" =~ ^v([0-9]+\.[0-9]+\.[0-9]+)$ ]]; then
    existing_head="${BASH_REMATCH[1]}"
    break
  fi
done < <(git tag --points-at "$sha" --sort=-v:refname)

if [ -n "$existing_head" ]; then
  echo "version=$existing_head"
  echo "sha=$sha"
  echo "released=true"
  exit 0
fi

# Find the highest clean v<major>.<minor>.<patch> tag across the repo.
max_patch=0
while IFS= read -r tag; do
  if [[ "$tag" =~ ^v${major}\.${minor}\.([0-9]+)$ ]]; then
    patch="${BASH_REMATCH[1]}"
    if (( 10#$patch > max_patch )); then
      max_patch=$((10#$patch))
    fi
  fi
done < <(git tag -l "v${major}.${minor}.*")

next_patch=$((max_patch + 1))
version="${major}.${minor}.${next_patch}"

echo "version=$version"
echo "sha=$sha"
echo "released=false"
