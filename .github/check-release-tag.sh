#!/usr/bin/env bash
# Reads the tags of the repository from standard input.
set -euo pipefail

tag=$1
version='^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'

if ! [[ $tag =~ $version ]]; then
  echo "::error::$tag is not a release tag. Use the form v1.2.3."
  exit 1
fi

highest=$({ grep -E "$version" || true; } | { grep -Fxv -- "$tag" || true; } | sort -V | tail -n 1)
if [[ -n $highest && $(printf '%s\n' "$highest" "$tag" | sort -V | tail -n 1) != "$tag" ]]; then
  echo "::error::$tag is not greater than the existing tag $highest."
  exit 1
fi
echo "$tag follows ${highest:-no earlier release}."
