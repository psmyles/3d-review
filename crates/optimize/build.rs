use std::path::{Path, PathBuf};

/// Compile the vendored C/C++ libraries.
///
/// They are separate `cc::Build` invocations because the trees disagree about
/// language and flags: meshoptimizer is exception-free C++ and ufbx_write is C.
/// One build cannot compile both correctly.
fn main() {
    product();
    build_meshoptimizer();
    build_ufbx_write();
    build_xatlas();
}

/// xatlas, behind the Unwrap operation (`src/xatlas/`).
fn build_xatlas() {
    let dir = Path::new("../../third_party/xatlas");
    for file in ["xatlas.cpp", "xatlas.h", "xatlas_c.h"] {
        println!("cargo:rerun-if-changed={}", dir.join(file).display());
    }
    exact_float(&mut cc::Build::new())
        .cpp(true)
        .file(dir.join("xatlas.cpp"))
        .include(dir)
        // Single-threaded: pieces run in parallel in the optimizer's own pool,
        // and xatlas's threads would make the result depend on scheduling.
        .define("XA_MULTITHREADED", "0")
        // The same code in every profile, so a debug build writes what a release
        // build does (D27).
        .define("XA_DEBUG", "0")
        // Its debug assertions use `assert`, which only `NDEBUG` turns off.
        .define("NDEBUG", None)
        .define("XATLAS_C_API", "1")
        .warnings(false)
        .compile("xatlas");
}

/// The product's name and version, from `product.json` (the one place they're set), for the
/// `generator` line of saved presets and the application fields of exported FBX files.
fn product() {
    const PRODUCT_JSON: &str = "../../product.json";
    println!("cargo:rerun-if-changed={PRODUCT_JSON}");
    let product: serde_json::Value = std::fs::read_to_string(PRODUCT_JSON)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(|| panic!("{PRODUCT_JSON} must parse"));
    for (var, key) in [
        ("REVIEW_PRODUCT", "productName"),
        ("REVIEW_VERSION", "version"),
    ] {
        let value = product
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_else(|| panic!("{PRODUCT_JSON} has no `{key}`"));
        println!("cargo:rustc-env={var}={value}");
    }
}

/// Floating point that rounds the same on every compiler: no fusing of `a * b + c`
/// into one FMA (Clang's default on Apple Silicon, where GCC on x86-64 cannot),
/// and no reassociation. The libraries' arithmetic reaches the written files, so
/// a contraction one OS makes and another does not is a byte that differs
/// (`docs/ARCHITECTURE.md`, D27).
fn exact_float(build: &mut cc::Build) -> &mut cc::Build {
    if build.get_compiler().is_like_msvc() {
        // Since Visual Studio 2022, `/fp:precise` contracts nothing
        // unless `/fp:contract` asks it to.
        build.flag("/fp:precise")
    } else {
        build.flag("-ffp-contract=off").flag("-fno-fast-math")
    }
}

fn build_meshoptimizer() {
    let dir = Path::new("../../third_party/meshoptimizer");
    let header = dir.join("meshoptimizer.h");

    println!("cargo:rerun-if-changed={}", dir.display());
    let sources = cpp_sources(dir);
    for source in &sources {
        println!("cargo:rerun-if-changed={}", source.display());
    }
    println!("cargo:rerun-if-changed={}", header.display());

    check_meshopt_header(&header);

    exact_float(&mut cc::Build::new())
        // meshoptimizer is C++ (no STL, no exceptions) behind a pure-C API.
        // `cpp(true)` also links the C++ runtime, which its default allocator
        // needs (global `operator new` / `operator delete`).
        .cpp(true)
        .files(&sources)
        .include(dir)
        .warnings(false)
        .compile("meshoptimizer");
}

fn build_ufbx_write() {
    let dir = Path::new("../../third_party/ufbx-write");
    let source = dir.join("ufbx_write.c");
    let header = dir.join("ufbx_write.h");
    let bridge_c = Path::new("src/export_bridge.c");
    let bridge_h = Path::new("src/export_bridge.h");

    for path in [&source, &header] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    println!("cargo:rerun-if-changed={}", bridge_c.display());
    println!("cargo:rerun-if-changed={}", bridge_h.display());

    // Two builds, not one: the bridge is this project's own C and compiles with
    // warnings **on**, which they cannot be while the vendored writer shares the
    // invocation. The bridge is emitted first so a linker that resolves in
    // command-line order sees it before the library it calls into.
    exact_float(&mut cc::Build::new())
        .file(bridge_c)
        .include(dir)
        .include("src")
        .warnings(true)
        // The vendored header the bridge includes declares nameless unions,
        // which MSVC's /W4 flags and we do not patch vendored source over. It is
        // suppressed by number so every *other* warning still reaches the log.
        .flag_if_supported("/wd4201")
        .compile("export_bridge");
    exact_float(&mut cc::Build::new())
        .file(&source)
        .include(dir)
        .warnings(false)
        .compile("ufbxwrite");

    // The vendored writer carries this project's patches
    // (`third_party/ufbx-write/review.patch`), and `src/ufbxw_probe.c` writes a
    // scene exercising each so `tests/ufbxw_patches.rs` can read it back. A
    // build script cannot see `cfg(test)`, so the probe is gated on the profile
    // instead: tests run under `dev`, and the release binary carries none of it.
    let probe_c = Path::new("src/ufbxw_probe.c");
    println!("cargo:rerun-if-changed={}", probe_c.display());
    println!("cargo:rerun-if-env-changed=PROFILE");
    println!("cargo:rustc-check-cfg=cfg(has_ufbxw_probe)");
    if std::env::var("PROFILE").as_deref() != Ok("release") {
        cc::Build::new()
            .file(probe_c)
            .include(dir)
            .warnings(true)
            .flag_if_supported("/wd4201")
            .compile("ufbxw_probe");
        println!("cargo:rustc-cfg=has_ufbxw_probe");
    }
}

/// The meshoptimizer release `src/ffi.rs` was written against.
const MESHOPT_PINNED_VERSION: u32 = 1030;

/// Refuse to build against a release of meshoptimizer `src/ffi.rs` was not written
/// for: a parameter list that changed would link all the same, and pass its
/// arguments in the wrong places.
fn check_meshopt_header(header: &Path) {
    let text = std::fs::read_to_string(header)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", header.display()));

    let version = text
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("#define MESHOPTIMIZER_VERSION")?
                .split_whitespace()
                .next()?
                .parse::<u32>()
                .ok()
        })
        .unwrap_or_else(|| panic!("{} has no MESHOPTIMIZER_VERSION", header.display()));
    assert!(
        version == MESHOPT_PINNED_VERSION,
        "third_party/meshoptimizer is version {version}, but crates/optimize/src/ffi.rs \
         is written against {MESHOPT_PINNED_VERSION}: bump the pin, then make \
         `cargo test -p xtask --test c_bindings` pass"
    );
}

/// Every `*.cpp` in the vendored directory, sorted so the compile order (and
/// therefore the archive layout) is reproducible across machines.
fn cpp_sources(dir: &Path) -> Vec<PathBuf> {
    let mut sources: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()))
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == "cpp").then_some(path)
        })
        .collect();
    sources.sort();
    sources
}
