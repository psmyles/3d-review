# The gate: everything that must pass before a change is claimed done.
#
# The checks README.md and docs/ARCHITECTURE.md name, in one command so there is
# no set to remember and no chance of running only some of them. Nothing here is
# new policy — the point is that "did you run the gate" has one answer.
#
# The PowerShell twin of `check.sh`; keep the two in step. GitHub runs both, on all
# three systems, for every push to main and every pull request
# (.github/workflows/check.yml).
#
# Every build is `--locked`: a Cargo.lock that does not match the manifests, or that a
# one-off patch to a local checkout was written into (Cargo.toml, `fire-decode`), fails
# here rather than after it is committed.
#
# Fixture-dependent suites are run with REVIEW_REQUIRE_FIXTURES=1, so a missing
# asset or an un-vendored dependency fails loudly instead of being skipped.
# Skipping is right for a fresh checkout and wrong here: without it a green run
# means "nothing was found to run" just as readily as "everything passed". Pass
# -AllowSkips for a checkout that genuinely lacks the fixtures.
#
# The tests that draw need a graphics device, and fail without one for the same reason.
# Pass -NoGpu on a machine that has none fit to test on; then they do not run at all.
#
# Needs the x64 Native Tools Command Prompt for VS 2022 (MSVC `cl` on PATH) so
# `cc` can build the vendored C.
[CmdletBinding()]
param(
    # Don't fail on a skipped fixture suite — for a checkout without
    # assets/test_models or a vendored tree.
    [switch]$AllowSkips,
    # Leave out the tests that draw - for a machine with no usable graphics device.
    [switch]$NoGpu,
    # Skip the shader bytecode freshness check (it needs no GPU, only the files).
    [switch]$NoShaderCheck
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Push-Location $repo
try {
    $failures = @()

    function Invoke-Step {
        param([string]$Name, [scriptblock]$Body)
        Write-Host ""
        Write-Host "=== $Name ===" -ForegroundColor Cyan
        # Reset first: a step that runs a *script* rather than a native command
        # leaves $LASTEXITCODE at whatever the previous native command set, so a
        # passing shader check would inherit a failing cargo test's 101.
        $global:LASTEXITCODE = 0
        $ok = $true
        try {
            & $Body
        } catch {
            Write-Host $_ -ForegroundColor Red
            $ok = $false
        }
        if (-not $ok -or $LASTEXITCODE -ne 0) {
            $script:failures += $Name
            Write-Host "$Name FAILED" -ForegroundColor Red
        }
    }

    Invoke-Step 'cargo fmt --check' { cargo fmt --all -- --check }
    Invoke-Step 'cargo clippy' { cargo clippy --locked --workspace --all-targets -- -D warnings }
    # The offline IBL bake is feature-gated, so the line above never compiles it:
    # `rhi/bake.rs`, the bake half of `ibl.rs`, the backend's readback leaf and
    # the `bake_ibl` binary would otherwise go unchecked until someone re-bakes.
    Invoke-Step 'cargo clippy (bake)' {
        cargo clippy --locked -p review-render --features bake --all-targets -- -D warnings
    }

    if (-not $AllowSkips) {
        $env:REVIEW_REQUIRE_FIXTURES = '1'
        $env:REVIEW_GPU_TESTS = 'require'
    }
    if ($NoGpu) {
        $env:REVIEW_GPU_TESTS = 'skip'
    }
    Invoke-Step 'cargo test' { cargo test --locked --workspace }
    Remove-Item Env:\REVIEW_REQUIRE_FIXTURES, Env:\REVIEW_GPU_TESTS -ErrorAction SilentlyContinue

    if (-not $NoShaderCheck) {
        Invoke-Step 'shader bytecode' {
            & (Join-Path $PSScriptRoot '../packaging/check-shader-bytecode.ps1')
        }
    }

    Write-Host ""
    if ($failures.Count -gt 0) {
        Write-Host ("FAILED: " + ($failures -join ', ')) -ForegroundColor Red
        exit 1
    }
    Write-Host "All checks passed." -ForegroundColor Green
} finally {
    Pop-Location
}
