<#
.SYNOPSIS
    Build the optimized 3D Review release exe and package it into a Windows
    installer with Inno Setup.

.DESCRIPTION
    One-command distribution build:
      1. Verifies the MSVC toolchain is on PATH (cc needs `cl`/`rc` to compile
         the vendored ufbx.c). Run from the "x64 Native Tools Command Prompt for
         VS 2022", or from a PowerShell launched within it.
      2. Reads product.json, the only place product identity and the version are
         set (the crates' build.rs files read it too).
      3. Regenerates the .ico application icon from the source PNG logo *only if*
         it is outdated (the exe resource icon and the installer icon both read
         it from disk at build time, so it must be current before the build).
      4. Regenerates the Environment-dropdown HDR thumbnails (they are baked into
         the exe via include_bytes!, so they must be current before the build).
      5. Re-bakes the BC6H IBL maps *only if* they are outdated (the .bin outputs
         are also include_bytes!'d, so they must be current before the build).
         The freshness gate keeps this a fast no-op unless a source HDR or the IBL
         precompute code changed; an actual re-bake needs a GPU.
      6. Builds the programs product.json lists for Windows, and the Explorer
         extension.
      7. Verifies the committed shader bytecode matches the shader beside it.
      8. Gathers the built programs in target\package-windows, locates ISCC.exe
         (Inno Setup 6) and compiles packaging\3d-review.iss, passing product
         metadata as /D defines, under the name every release carries for the
         updater (product.json's update.asset).
      9. Writes the installer's SHA-256 beside it.

    Output: dist\<update.asset> (dist\3d-review-setup-windows-x64.exe) and its
    .sha256. Upload both to the GitHub release: installed copies update themselves
    from them. The version is in the release's tag, not the file's name.

    It edits no tracked files: everything it writes goes to target\ and dist\.

.EXAMPLE
    pwsh packaging\build-windows-installer.ps1
#>
[CmdletBinding()]
param(
    [switch] $SkipBuild
)

$ErrorActionPreference = 'Stop'

# Repo root = parent of this script's folder.
$repoRoot = Split-Path -Parent $PSScriptRoot
$productJson = Join-Path $repoRoot 'product.json'
$issScript = Join-Path $PSScriptRoot '3d-review.iss'

# --- 1. Toolchain check --------------------------------------------------------
if (-not $SkipBuild) {
    if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue)) {
        throw "MSVC 'cl.exe' not found on PATH. Run this from the 'x64 Native Tools Command Prompt for VS 2022' so 'cc' can compile ufbx.c."
    }
}

# --- 2. Read product metadata ---------------------------------------------------
# Read before anything is built. The crates' build.rs files read the same file, so the
# exe's version resource, the console tool and the installer all name this version.
if (-not (Test-Path $productJson)) { throw "product.json not found at $productJson." }
$meta = Get-Content $productJson -Raw | ConvertFrom-Json

$appName = $meta.productName
$appVersion = $meta.version
$appPublisher = $meta.publisher
$appFileStem = $meta.exeName
$appExe = "$appFileStem.exe"
$appProgId = $meta.fileAssociation.progId
$appTypeName = $meta.fileAssociation.typeName
$appUrl = $meta.homepage
# The Explorer shell extension's identity (crates\shell-windows reads the same
# fields in its build.rs). Inno takes the GUIDs without braces; see 3d-review.iss.
$shellDll = $meta.shellExtension.dllName
$thumbnailGuid = $meta.shellExtension.thumbnailClsid.Trim('{', '}')
$previewGuid = $meta.shellExtension.previewClsid.Trim('{', '}')
$previewAppGuid = $meta.shellExtension.previewAppId.Trim('{', '}')
# The installer every release carries for the updater (crates\update reads the same
# field): installed copies download it by this name from the latest release.
$releaseAsset = $meta.update.asset
if ([string]::IsNullOrWhiteSpace($releaseAsset)) {
    throw "product.json is missing update.asset (the installer's name in every release)."
}
# ISCC adds ".exe" to OutputBaseFilename itself.
if (-not $releaseAsset.EndsWith('.exe')) {
    throw "product.json's update.asset must end in .exe: $releaseAsset"
}
$outputBase = $releaseAsset.Substring(0, $releaseAsset.Length - 4)
# What the installer puts beside each other: the one list of programs, which
# scripts/programs.sh reads for the other two systems. `on` marks a program that
# ships on a single system.
$programs = @($meta.programs | Where-Object { -not $_.on -or $_.on -eq 'windows' })
if ($programs.Count -eq 0) { throw 'product.json lists no programs to ship.' }
# The starter presets, which review3d-cli has compiled in as well: the files are for
# opening in the viewer's Opt workspace.
if ([string]::IsNullOrWhiteSpace($meta.presets)) { throw 'product.json names no presets folder.' }
$presets = @(Get-ChildItem -Path (Join-Path $repoRoot $meta.presets) -Filter '*.json' -ErrorAction SilentlyContinue)
if ($presets.Count -eq 0) { throw "No presets found in $($meta.presets)." }

# --- 3. Regenerate the app icon -------------------------------------------------
# The .ico is read from disk by both crates/app/build.rs (exe resource icon) and
# 3d-review.iss (installer icon), so it must be current before either runs.
if (-not $SkipBuild) {
    Write-Host '==> Checking app icon freshness...' -ForegroundColor Cyan
    & (Join-Path $PSScriptRoot 'generate-app-icons.ps1')
}

# --- 4. Regenerate HDR thumbnails ----------------------------------------------
# The Environment-dropdown previews are include_bytes!-embedded, so they must be
# refreshed from the source HDRs before the build bakes them in.
if (-not $SkipBuild) {
    Write-Host '==> Regenerating HDR thumbnails...' -ForegroundColor Cyan
    & (Join-Path $PSScriptRoot 'generate-hdr-thumbnails.ps1')
}

# --- 5. Re-bake IBL maps if outdated -------------------------------------------
# The baked IBL maps (BC6H env/irradiance/prefilter cubes + the BRDF LUT) are
# include_bytes!-embedded too, so they must be current before the build. Unlike
# the thumbnails, baking is a GPU + slow-compile step — so the script only runs
# the actual bake when its .bin outputs are stale vs the source HDRs / IBL code;
# otherwise this is a fast no-op (no GPU touched).
if (-not $SkipBuild) {
    Write-Host '==> Checking IBL bake freshness...' -ForegroundColor Cyan
    & (Join-Path $PSScriptRoot 'generate-ibl-bake.ps1')
}

# --- 6. Build the programs ------------------------------------------------------
if (-not $SkipBuild) {
    Push-Location $repoRoot
    try {
        # One cargo run each: built in one, they would share every feature any of them
        # turns on, and the console tool would link the interface library only the
        # viewer needs.
        foreach ($program in $programs) {
            Write-Host "==> Building $($program.name).exe..." -ForegroundColor Cyan
            & cargo build --release -p $program.package
            if ($LASTEXITCODE -ne 0) { throw "cargo build of $($program.name).exe failed (exit $LASTEXITCODE)." }
        }
        # The Explorer thumbnail + preview extension, with its own profile: release,
        # but unwinding on panic, since it runs inside processes Explorer owns.
        Write-Host '==> Building the Explorer extension...' -ForegroundColor Cyan
        & cargo build --profile release-shell -p review-shell-windows
        if ($LASTEXITCODE -ne 0) { throw "cargo build of review-shell-windows failed (exit $LASTEXITCODE)." }
    }
    finally {
        Pop-Location
    }
}

# --- 7. Verify the committed shader bytecode -----------------------------------
# The viewer `include_bytes!`s blobs committed beside the generated shader sources
# and compiles nothing at run time, so an installer must not ship bytecode that is
# not the shader beside it. build.rs rebuilds a stale blob where fxc is present (the
# step above) and only *warns* where it is not; this fails instead — and it is what
# catches a shader rebuilt on the Mac and not here, which no timestamp comparison can
# (`docs/ARCHITECTURE.md`, Platform decisions D5).
Write-Host '==> Checking shader bytecode...' -ForegroundColor Cyan
& (Join-Path $PSScriptRoot 'check-shader-bytecode.ps1')

# --- 7b. Verify the license notices are present ---------------------------------
# 3d-review.iss installs these beside the exe. The statically linked exe carries
# code from many other projects whose licenses require their notices to travel
# with the binary, so an installer without them is a compliance bug, not a
# cosmetic one. Fail here with a clear message rather than letting ISCC report a
# missing source file.
Write-Host '==> Verifying license notices...' -ForegroundColor Cyan
$noticeFiles = 'LICENSE', 'docs\THIRD-PARTY-NOTICES.md', 'docs\CREDITS.md'
$absent = $noticeFiles | Where-Object { -not (Test-Path (Join-Path $repoRoot $_)) }
if ($absent) { throw "Missing license file(s) the installer must ship: $($absent -join ', ')" }
$licenseTexts = @(Get-ChildItem -Path (Join-Path $repoRoot 'licenses') -Filter '*.txt' -ErrorAction SilentlyContinue)
if ($licenseTexts.Count -eq 0) { throw "No license texts found in $repoRoot\licenses\ (the installer ships licenses\*.txt)" }
Write-Host "    $($noticeFiles.Count) notice files + $($licenseTexts.Count) license texts."

# --- 8. Package the installer ---------------------------------------------------
# The programs go to a folder of their own, which 3d-review.iss installs whole, so
# one added to product.json's list needs no entry of its own there.
$stageDir = Join-Path $repoRoot 'target\package-windows'
if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
foreach ($program in $programs) {
    $builtPath = Join-Path $repoRoot "target\release\$($program.name).exe"
    if (-not (Test-Path $builtPath)) {
        throw "$($program.name).exe not found at $builtPath. Run without -SkipBuild, or build first."
    }
    Copy-Item -LiteralPath $builtPath -Destination $stageDir
}
$stagedPresets = Join-Path $stageDir 'presets'
New-Item -ItemType Directory -Force -Path $stagedPresets | Out-Null
$presets | Copy-Item -Destination $stagedPresets
$shellPath = Join-Path $repoRoot 'target\release-shell\review_shell.dll'
if (-not (Test-Path $shellPath)) {
    throw "review_shell.dll not found at $shellPath. Run without -SkipBuild, or build first."
}

# ISCC (Inno Setup 6) reads packaging\3d-review.iss and takes the product metadata
# above as /D defines.
$iscc = (Get-Command 'ISCC.exe' -ErrorAction SilentlyContinue)?.Source
if (-not $iscc) {
    $candidates = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    )
    $iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $iscc) {
    throw "ISCC.exe (Inno Setup 6) not found. Install from https://jrsoftware.org/isdl.php or add it to PATH."
}

$distDir = Join-Path $repoRoot 'dist'
New-Item -ItemType Directory -Force -Path $distDir | Out-Null

Write-Host "==> Packaging installer for $appName $appVersion..." -ForegroundColor Cyan
& $iscc `
    "/DMyAppName=$appName" `
    "/DMyAppVersion=$appVersion" `
    "/DMyAppPublisher=$appPublisher" `
    "/DMyAppExe=$appExe" `
    "/DMyOutputBase=$outputBase" `
    "/DMyAppProgId=$appProgId" `
    "/DMyAppTypeName=$appTypeName" `
    "/DMyAppUrl=$appUrl" `
    "/DMyShellDll=$shellDll" `
    "/DMyThumbnailGuid=$thumbnailGuid" `
    "/DMyPreviewGuid=$previewGuid" `
    "/DMyPreviewAppGuid=$previewAppGuid" `
    $issScript
if ($LASTEXITCODE -ne 0) { throw "ISCC failed (exit $LASTEXITCODE)." }

$installer = Join-Path $distDir $releaseAsset
if (-not (Test-Path $installer)) { throw "ISCC reported success but $installer is missing." }

# --- 9. Its SHA-256 ---------------------------------------------------------------
# Installed copies update themselves from the latest GitHub release (review3d-update):
# they download <update.asset> from it by that fixed name, and check it against
# <update.asset>.sha256 (sha256sum's format: "<hex>  <name>").
Write-Host "==> Writing $releaseAsset.sha256..." -ForegroundColor Cyan
$hash = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash.ToLowerInvariant()
$sums = "$installer.sha256"
[IO.File]::WriteAllText($sums, "$hash  $releaseAsset`n")

Write-Host "==> Done. For the GitHub release, upload: $installer and $sums" -ForegroundColor Green
