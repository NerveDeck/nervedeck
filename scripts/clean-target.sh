#!/bin/sh
# scripts/clean-target.sh
# Deletes the build folders of this work once they are over the limit. Cargo never removes old builds by itself.
#   scripts/clean-target.sh        limit 10 GB per repo
#   scripts/clean-target.sh now    always
cd "$(dirname "$0")/.." || exit 1
limit=${1:-10}
for repo in . ../nervedeck-sdk ../nervedeck-plugins; do
  # Cargo writes the first only when it makes the folder itself, not when scripts/e2e was there before it.
  [ -f "$repo/target/CACHEDIR.TAG" ] || [ -f "$repo/target/.rustc_info.json" ] || continue
  size=$(du -sm "$repo/target" | cut -f1)
  if [ "$limit" = now ] || [ "$size" -gt $((limit * 1024)) ]; then
    echo "$repo/target: $size MB, cleaning"
    (cd "$repo" && cargo clean)
  else
    echo "$repo/target: $size MB of $((limit * 1024))"
  fi
done
