fn main() {
    const UFBX: &str = "../../third_party/ufbx";
    for watched in [
        "../../third_party/ufbx/ufbx.c",
        "../../third_party/ufbx/ufbx.h",
        "src/ufbx_bridge.c",
        "src/ufbx_bridge.h",
        "src/ufbx_extras.c",
        "src/ufbx_extras.h",
        "src/ufbx_internal.h",
    ] {
        println!("cargo:rerun-if-changed={watched}");
    }

    // Two builds, not one: the bridge is this project's own C and compiles with
    // warnings **on**, which they cannot be while the vendored amalgamation shares
    // the invocation. The bridge is emitted first so a linker that resolves in
    // command-line order sees it before the library it calls into.
    exact_float(&mut cc::Build::new())
        .file("src/ufbx_bridge.c")
        // The source-property capture is the bridge's second file: same
        // extraction call, same warnings-on build.
        .file("src/ufbx_extras.c")
        .include(UFBX)
        .include("src")
        .warnings(true)
        .compile("ufbx_bridge");
    exact_float(&mut cc::Build::new())
        .file(format!("{UFBX}/ufbx.c"))
        .include(UFBX)
        .warnings(false)
        .compile("ufbx");
}

/// Floating point that rounds the same on every compiler: no fusing of `a * b + c`
/// into one FMA (Clang's default on Apple Silicon, where GCC on x86-64 cannot),
/// and no reassociation. ufbx's transforms and tangent maths reach every vertex
/// the optimizer writes (`docs/ARCHITECTURE.md`, D27).
fn exact_float(build: &mut cc::Build) -> &mut cc::Build {
    if build.get_compiler().is_like_msvc() {
        // Since Visual Studio 2022, `/fp:precise` contracts nothing
        // unless `/fp:contract` asks it to.
        build.flag("/fp:precise")
    } else {
        build.flag("-ffp-contract=off").flag("-fno-fast-math")
    }
}
