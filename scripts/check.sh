#!/bin/sh
# scripts/check.sh: the tests, then the clean-up (also after a failed test).
cd "$(dirname "$0")/.." || exit 1
cargo test --workspace "$@"
result=$?
scripts/clean-target.sh
exit $result
