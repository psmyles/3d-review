# What a release ships, read from product.json: its `programs`, and the starter presets
# in the folder its `presets` names. That file is the one place either is listed, and
# every packaging script works from it (this file for macOS and Linux,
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
