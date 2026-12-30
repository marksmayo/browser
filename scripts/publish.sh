#!/bin/bash
# Used by CI: rebuild the generated parts of the README from results/ and push them to main.
# Main may move meanwhile, so each try starts again from its latest commit.
set -e
# In a function, so that it is read whole before the checkout replaces this file.
main() {
  message=$1
  git config user.name "github-actions[bot]"
  git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
  new=$(mktemp -d)
  # Only what this run measured: the rest may be newer on main.
  git diff --name-only --diff-filter=d HEAD -- results docs/window.png docs/help.png > "$new/changed"
  git ls-files --others --exclude-standard results docs/window.png docs/help.png >> "$new/changed"
  while read -r f; do cp "$f" "$new/$(basename "$f")"; done < "$new/changed"
  for try in 1 2 3 4 5; do
    git fetch -q origin main
    git checkout -q -f -B main origin/main
    while read -r f; do
      cp "$new/$(basename "$f")" "$f"
    done < "$new/changed"
    python3 scripts/charts.py
    python3 scripts/podium.py
    python3 scripts/engines.py
    python3 scripts/badges.py
    git add README.md results docs
    if git diff --cached --quiet; then
      echo "nothing new"
      exit 0
    fi
    git commit -q -m "$message"
    git push origin HEAD:main && exit 0
    sleep $((try * 5))
  done
  exit 1
}
main "$@"
