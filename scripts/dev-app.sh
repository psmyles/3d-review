#!/usr/bin/env bash
# Wrap the built binary in a minimal .app bundle so 3D Review can be run from Finder / the Dock
# like a real macOS app, and optionally launch it on a model.
#
# This is the *development* bundle, not the shipping one. `scripts/build-mac.sh` produces the real
# thing: the .icns, the `.fbx` document type that puts 3D Review in Finder's "Open With", `codesign
# --options runtime`, notarization and the .dmg. This one exists because it is far faster — no
# icon, no signing, and it can take a debug build — and because it is the only way to exercise the
# two shell leaves at all: a bare executable gets no menu bar, no Dock presence, no proper
# activation, and is not what `open` hands file arguments to (docs/ARCHITECTURE.md,
# Platform decisions D14/D15).
#
#   scripts/dev-app.sh                          build release, bundle, print the path
#   scripts/dev-app.sh assets/.../SM_x.fbx      ... and launch it on that model
#   scripts/dev-app.sh --debug SM_x.fbx         bundle the debug build instead (faster iteration)
#   scripts/dev-app.sh --no-build               re-bundle whatever is already built
#   scripts/dev-app.sh --no-quicklook           leave the Quick Look extensions out
#
# The bundle carries the Quick Look extensions (scripts/build-quicklook.sh), signed ad hoc and
# registered with Launch Services, so Finder's thumbnails and Space preview of an .fbx come from
# this build. `qlmanage -r` makes Quick Look forget what it cached from an earlier one.
#
# Known gap at this stage, so it is not mistaken for a bug: a generic icon. The bundle declares
# .fbx at `Alternate` rank, so it appears in "Open With" without taking the extension away from
# whatever owns it; `open -a` and a drop on the Dock icon name the app explicitly.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
profile=release
build=1
quicklook=1
args=()

while [[ $# -gt 0 ]]; do
    case "$1" in
        --debug)    profile=debug; shift ;;
        --release)  profile=release; shift ;;
        --no-build) build=0; shift ;;
        --no-quicklook) quicklook=0; shift ;;
        -h|--help)  awk 'NR > 1 { if (!/^#/) exit; sub(/^# ?/, ""); print }' "${BASH_SOURCE[0]}"; exit 0 ;;
        *)          args+=("$1"); shift ;;
    esac
done

# Product metadata comes from product.json, the same single source crates/app/build.rs reads, so
# the bundle cannot drift from the binary it wraps. plutil reads JSON, so this needs nothing
# installed.
name="$(plutil -extract productName raw -o - "$repo/product.json")"
version="$(plutil -extract version raw -o - "$repo/product.json")"
exe="$(plutil -extract exeName raw -o - "$repo/product.json")"
content_type="$(plutil -extract fileAssociation.macContentType raw -o - "$repo/product.json")"
file_type_name="$(plutil -extract fileAssociation.typeName raw -o - "$repo/product.json")"

# shipped_programs, build_programs and ship_presets: what product.json lists for a release.
. "$repo/scripts/programs.sh"

if [[ $build -eq 1 ]]; then
    if [[ $profile == release ]]; then
        build_programs macos --release
    else
        build_programs macos
    fi
fi

bin="$repo/target/$profile/$exe"
[[ -x "$bin" ]] || { echo "no $profile binary at $bin — drop --no-build?" >&2; exit 1; }

app="$repo/target/$name.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$bin" "$app/Contents/MacOS/$name"
# The programs beside the viewer, where the release bundle has them - so a tool that finds
# the app by its bundle id finds review3d-cli in a dev bundle too, and review3d-cli its
# render engine. One that --no-build found unbuilt is left out.
for program in $(shipped_programs macos); do
    if [[ $program != "$exe" && -x "$repo/target/$profile/$program" ]]; then
        cp "$repo/target/$profile/$program" "$app/Contents/MacOS/$program"
    fi
done
ship_presets "$app/Contents/Resources"

# NSHighResolutionCapable is not optional: without it macOS runs the window through 1x scaling and
# every pixel is blurry on a Retina display, which would make the scene look like the port had
# broken the viewport when it had not.
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key>         <string>$name</string>
    <key>CFBundleIdentifier</key>         <string>com.psmyles.3d-review.dev</string>
    <key>CFBundleName</key>               <string>$name</string>
    <key>CFBundleDisplayName</key>        <string>$name ($profile)</string>
    <key>CFBundlePackageType</key>        <string>APPL</string>
    <key>CFBundleShortVersionString</key> <string>$version</string>
    <key>CFBundleVersion</key>            <string>$version</string>
    <key>LSMinimumSystemVersion</key>     <string>11.0</string>
    <key>NSHighResolutionCapable</key>    <true/>
    <!-- Quick Look picks among the extensions for a type by the apps that declare it, so the
         dev bundle claims .fbx the way the release one does: Alternate, never the owner. -->
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>       <string>$file_type_name</string>
            <key>CFBundleTypeRole</key>       <string>Viewer</string>
            <key>LSHandlerRank</key>          <string>Alternate</string>
            <key>LSItemContentTypes</key>     <array><string>$content_type</string></array>
        </dict>
    </array>
</dict>
</plist>
PLIST

if [[ $quicklook -eq 1 ]]; then
    ql_args=()
    [[ $profile == debug ]] && ql_args+=(--debug)
    [[ $build -eq 1 ]] || ql_args+=(--no-build)
    # The `+` form: bash 3.2, which macOS ships, calls an empty array unbound under `set -u`.
    "$repo/scripts/build-quicklook.sh" "$app" com.psmyles.3d-review.dev ${ql_args[@]+"${ql_args[@]}"}
    # Ad hoc, like the extensions inside it: Launch Services will not register the extensions of
    # an app whose own signature does not cover them.
    codesign --force --sign - "$app"
    /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister \
        -f "$app"
    # Registering the app is not enough for PlugInKit to see a bundle outside /Applications.
    pluginkit -a "$app/Contents/PlugIns/ReviewThumbnail.appex" "$app/Contents/PlugIns/ReviewPreview.appex"
fi

echo "bundled $profile build -> $app"

[[ ${#args[@]} -eq 0 ]] && exit 0

# Launch Services keys an `open` on the bundle, not on the binary inside it, so an older instance
# of this same dev bundle would take the file (D14's whole point) and you would be testing the
# build you just replaced. Retire it first.
if pkill -f "$app/Contents/MacOS/$name" 2>/dev/null; then
    echo "(stopped the previous $name dev instance so this build is the one that opens)"
    sleep 0.3
fi

# Absolute paths: `open` does not resolve arguments against the caller's working directory.
abs=()
for a in "${args[@]}"; do
    [[ "$a" == /* ]] && abs+=("$a") || abs+=("$PWD/$a")
done
# `-a` is load-bearing: it means "open these files *with* this app", which goes through Launch
# Services and arrives as `application:openURLs:` — the path D14 exists for, and the one worth
# testing. Without it `open` treats the app and the file as two things to open independently, and
# the .fbx goes to whatever the system default handler is (Preview, which cannot read one).
# `--args` would be wrong too: that delivers the path as argv, exercising the Windows path on a Mac.
open -a "$app" "${abs[@]}"
