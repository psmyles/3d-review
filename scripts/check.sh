#!/usr/bin/env bash
# The gate: everything that must pass before a change is claimed done.
#
# The checks README.md and docs/ARCHITECTURE.md name, in one command so there is
# no set to remember and no chance of running only some of them. Nothing here is
# new policy — the point is that "did you run the gate" has one answer.
#
# The bash twin of `check.ps1`; keep the two in step. GitHub runs both, on all three
# systems, for every push to main and every pull request (.github/workflows/check.yml).
#
# Every build is `--locked`: a Cargo.lock that does not match the manifests, or that a
# one-off patch to a local checkout was written into (Cargo.toml, `fire-decode`), fails
# here rather than after it is committed.
#
# Fixture-dependent suites are run with REVIEW_REQUIRE_FIXTURES=1, so a missing
# asset or an un-vendored dependency fails loudly instead of being skipped.
# Skipping is right for a fresh checkout and wrong here: without it a green run
# means "nothing was found to run" just as readily as "everything passed". Pass
# --allow-skips for a checkout that genuinely lacks the fixtures.
#
# The tests that draw need a graphics device, and fail without one for the same reason.
# Pass --no-gpu on a machine that has none fit to test on; then they do not run at all.
set -uo pipefail

allow_skips=0
no_gpu=0
no_shader_check=0
for arg in "$@"; do
    case "$arg" in
        --allow-skips) allow_skips=1 ;;
        --no-gpu) no_gpu=1 ;;
        --no-shader-check) no_shader_check=1 ;;
        *) echo "unknown option: $arg" >&2; exit 2 ;;
    esac
done

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$script_dir/.."

failures=()

step() {
    local name="$1"; shift
    echo
    echo "=== $name ==="
    if ! "$@"; then
        failures+=("$name")
        echo "$name FAILED" >&2
    fi
}

step 'cargo fmt --check' cargo fmt --all -- --check
step 'cargo clippy' cargo clippy --locked --workspace --all-targets -- -D warnings
# The offline IBL bake is feature-gated, so the line above never compiles it:
# `rhi/bake.rs`, the bake half of `ibl.rs`, the backend's readback leaf and the
# `bake_ibl` binary would otherwise go unchecked until someone re-bakes.
step 'cargo clippy (bake)' cargo clippy --locked -p review-render --features bake --all-targets -- -D warnings

if [ "$allow_skips" -eq 0 ]; then
    export REVIEW_REQUIRE_FIXTURES=1
    export REVIEW_GPU_TESTS=require
fi
if [ "$no_gpu" -eq 1 ]; then
    export REVIEW_GPU_TESTS=skip
fi
step 'cargo test' cargo test --locked --workspace
unset REVIEW_REQUIRE_FIXTURES REVIEW_GPU_TESTS

if [ "$no_shader_check" -eq 0 ]; then
    step 'shader bytecode' "$script_dir/../packaging/check-shader-bytecode.sh"
fi

echo
if [ "${#failures[@]}" -gt 0 ]; then
    printf 'FAILED: %s\n' "$(IFS=', '; echo "${failures[*]}")" >&2
    exit 1
fi
echo "All checks passed."
