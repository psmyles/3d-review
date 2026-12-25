# What a release ships, read from product.json: its `programs`, the starter presets in
# the folder its `presets` names, and the `fileTypes` it opens. That file is the one
# place any of them is listed, and every packaging script works from it (this file for macOS and Linux,
# build-windows-installer.ps1 for Windows), so a program added there is built, signed
# and packed on every system.
#
# Sourced by a script that has set `repo` to the checkout. A program's entry names the
# cargo package, the program it builds and, for one that ships on a single system, which:
#
#   { "package": "review-update", "name": "review3d-update", "on": "windows" }
#
# Each entry is one line of the file, so a line match reads it and no JSON tool has to
# be installed. `xtask/tests/shipped_programs.rs` holds that to what a parser reads.

# `<package> <name>` for each program that ships on system $1 (`macos`, `linux`).
_programs_on() {
    sed -n 's/^ *{ "package": "\([^"]*\)", "name": "\([^"]*\)"\(, "on": "\([^"]*\)"\)\{0,1\} },\{0,1\}$/\1 \2 \4/p' \
        "$repo/product.json" | awk -v on="$1" '$3 == "" || $3 == on { print $1, $2 }'
}

# The names of the programs that ship on system $1, as built and as shipped.
shipped_programs() { _programs_on "$1" | cut -d ' ' -f 2; }

# Build the programs that ship on system $1, passing cargo the arguments after it. One
# cargo run each: built in one, they would share every feature any of them turns on,
# and the console tool would link the interface library only the viewer needs.
build_programs() {
    local system="$1" package
    shift
    for package in $(_programs_on "$system" | cut -d ' ' -f 1); do
        cargo build --manifest-path "$repo/Cargo.toml" --package "$package" "$@" || return
    done
}

# Put the starter presets in $1/presets. review3d-cli has them compiled in and runs them
# by name; the files are for opening in the viewer's Opt workspace.
ship_presets() {
    local from
    from="$(sed -n 's/^  "presets": "\([^"]*\)",\{0,1\}$/\1/p' "$repo/product.json")"
    [[ -n "$from" ]] || { echo "product.json names no presets folder" >&2; return 1; }
    mkdir -p "$1/presets" && cp "$repo/$from"/*.json "$1/presets/"
}

# `<extension> <macOS content type> <name>` for each file type 3D Review opens.
_file_types() {
    sed -n 's/^ *{ "extension": "\.\([^"]*\)", "progId": "[^"]*", "typeName": "\([^"]*\)", "macContentType": "\([^"]*\)" },\{0,1\}$/\1 \3 \2/p' \
        "$repo/product.json"
}

# The entries of an app's CFBundleDocumentTypes: a file type each, with the icon $1 when
# one is given.
#
# `LSHandlerRank = Alternate` rather than Owner is deliberate (D12): 3D Review volunteers
# for its types and appears in "Open With", but does not take one away from whatever
# already claims it. The user chooses, in Get Info > Change All.
mac_document_types() {
    local icon="${1:-}" extension content_type type_name
    [[ -z "$icon" ]] || icon="
            <key>CFBundleTypeIconFile</key>   <string>$icon</string>"
    _file_types | while read -r extension content_type type_name; do
        cat <<PLIST
        <dict>
            <key>CFBundleTypeName</key>       <string>$type_name</string>
            <key>CFBundleTypeRole</key>       <string>Viewer</string>
            <key>LSHandlerRank</key>          <string>Alternate</string>$icon
            <key>LSItemContentTypes</key>     <array><string>$content_type</string></array>
        </dict>
PLIST
    done
}

# The entries of an app's UTImportedTypeDeclarations. Quick Look extensions register by
# type, not by extension, so these are what the two in PlugIns/ name. Imported, not
# exported: the identifiers are Autodesk's and Khronos's, and current macOS already
# declares them in CoreTypes - this is the declaration for a system that does not.
mac_imported_types() {
    local extension content_type type_name
    _file_types | while read -r extension content_type type_name; do
        cat <<PLIST
        <dict>
            <key>UTTypeIdentifier</key>       <string>$content_type</string>
            <key>UTTypeDescription</key>      <string>$type_name</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.data</string>
                <string>public.3d-content</string>
            </array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>$extension</string>
                </array>
            </dict>
        </dict>
PLIST
    done
}

# The entries of a Quick Look extension's QLSupportedContentTypes.
mac_content_types() {
    local extension content_type type_name
    _file_types | while read -r extension content_type type_name; do
        echo "                <string>$content_type</string>"
    done
}
