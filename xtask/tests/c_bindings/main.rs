//! What Rust and C each say about the data and the functions they share.
//!
//! The Rust side of a C library is written by hand from its header, and nothing
//! compiles the two together. A field added to one of them alone, or two that changed
//! places, builds on both; every field after it is then read from the wrong bytes, and
//! a count from there is a read past the end of a buffer.
//!
//! So both are read here as text, the C in `c.rs` and the Rust in `rust.rs`, and
//! compared from the functions down: the same parameters and result, and the same
//! fields in the same order with the same types, through every struct one of them
//! reaches.

mod c;
mod rust;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use c::Header;
use rust::Calls;

/// One library, as each language has it.
struct Binding {
    calls: Calls,
    /// In the order they include each other.
    c: &'static [&'static str],
    /// The files with the functions and the structs, and any other that names the
    /// length of an array in them.
    rust: &'static [&'static str],
}

const BINDINGS: &[Binding] = &[
    Binding {
        calls: Calls::C,
        c: &[
            "crates/import/src/ufbx_extras.h",
            "crates/import/src/ufbx_bridge.h",
        ],
        rust: &[
            "crates/import/src/ffi/bridge.rs",
            "crates/import/src/ffi/raw_scene.rs",
            "crates/import/src/ffi/raw_extras.rs",
            "crates/model/src/scene.rs",
        ],
    },
    Binding {
        calls: Calls::C,
        c: &[
            "crates/optimize/src/export_bridge.h",
            "crates/optimize/src/ufbxw_probe.c",
        ],
        rust: &["crates/optimize/src/export_ffi.rs"],
    },
    Binding {
        calls: Calls::C,
        c: &["third_party/meshoptimizer/meshoptimizer.h"],
        rust: &["crates/optimize/src/ffi.rs"],
    },
    Binding {
        calls: Calls::C,
        c: &["third_party/xatlas/xatlas_c.h"],
        rust: &["crates/optimize/src/xatlas/ffi.rs"],
    },
    Binding {
        calls: Calls::Rust,
        c: &["crates/shell-quicklook/include/review_quicklook.h"],
        rust: &[
            "crates/shell-quicklook/src/image.rs",
            "crates/shell-quicklook/src/preview.rs",
            "crates/shell-quicklook/src/thumbnail.rs",
        ],
    },
];

/// Whether what a pointer leads to may be written.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Access {
    Read,
    Write,
}

/// A type, put the same way for both languages.
#[derive(Debug, Clone, PartialEq)]
enum Type {
    /// By Rust's name for it: `u32`, `c_char`, and `c_void` for nothing.
    Plain(String),
    Pointer(Access, Box<Type>),
    Array(Box<Type>, usize),
    /// A pointer to one, as both languages pass them.
    Function(Box<Signature>),
    /// By the name its own side gives it.
    Struct(String),
}

impl Type {
    fn plain(name: &str) -> Self {
        Type::Plain(name.to_owned())
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Plain(name) | Type::Struct(name) => f.write_str(name),
            Type::Pointer(Access::Read, to) => write!(f, "*const {to}"),
            Type::Pointer(Access::Write, to) => write!(f, "*mut {to}"),
            Type::Array(of, length) => write!(f, "[{of}; {length}]"),
            Type::Function(_) => f.write_str("a function"),
        }
    }
}

/// A field or a parameter, with no name where the declaration gives none.
type Field = (String, Type);

#[derive(Debug, Clone, PartialEq)]
struct Signature {
    takes: Vec<Field>,
    gives: Type,
}

/// What one language declares. A struct that is only ever behind a pointer, and that
/// the other side never sees into, is not among the structs.
#[derive(Debug, Default)]
struct Side {
    functions: BTreeMap<String, Signature>,
    structs: BTreeMap<String, Vec<Field>>,
}

/// Every way `c` and `rust` differ, one line each.
fn differences(c: &Side, rust: &Side, calls: Calls) -> Vec<String> {
    let mut comparison = Comparison {
        c,
        rust,
        pairs: BTreeMap::new(),
        found: Vec::new(),
    };
    let (caller, callee) = match calls {
        Calls::C => (rust, c),
        Calls::Rust => (c, rust),
    };
    for name in caller.functions.keys() {
        match (c.functions.get(name), rust.functions.get(name)) {
            (Some(c), Some(rust)) => comparison.signatures(name, c, rust),
            _ => comparison
                .found
                .push(format!("{name} is called and not there")),
        }
    }
    // A library has more than Rust calls. What Rust has for C is all for C.
    if calls == Calls::Rust {
        for name in callee
            .functions
            .keys()
            .filter(|name| !caller.functions.contains_key(*name))
        {
            comparison
                .found
                .push(format!("{name} is not in the header"));
        }
    }
    // One nothing reached was held against nothing.
    let reached: BTreeSet<&String> = comparison.pairs.values().collect();
    for name in rust.structs.keys().filter(|name| !reached.contains(name)) {
        comparison.found.push(format!("no function reaches {name}"));
    }
    comparison.found
}

struct Comparison<'a> {
    c: &'a Side,
    rust: &'a Side,
    /// The Rust struct each C one was met as.
    pairs: BTreeMap<String, String>,
    found: Vec<String>,
}

impl Comparison<'_> {
    fn signatures(&mut self, at: &str, c: &Signature, rust: &Signature) {
        self.lists(at, &c.takes, &rust.takes);
        self.types(&format!("the result of {at}"), &c.gives, &rust.gives);
    }

    /// The fields of a struct, or a function's parameters. Only the first difference is
    /// told: the fields after one that is missing all look wrong.
    fn lists(&mut self, at: &str, c: &[Field], rust: &[Field]) {
        for ((c_name, c), (rust_name, rust)) in c.iter().zip(rust) {
            if !same_name(c_name, rust_name) {
                self.found
                    .push(format!("{at}: {c_name} in C is {rust_name} in Rust"));
                return;
            }
            let before = self.found.len();
            self.types(&format!("{at}: {c_name}"), c, rust);
            if self.found.len() > before {
                return;
            }
        }
        let named = |(name, is): &Field| match name.as_str() {
            "" => format!("one more {is}"),
            name => name.to_owned(),
        };
        if let Some(field) = c.get(rust.len()) {
            self.found
                .push(format!("{at}: {} is not in Rust", named(field)));
        } else if let Some(field) = rust.get(c.len()) {
            self.found
                .push(format!("{at}: {} is not in C", named(field)));
        }
    }

    fn types(&mut self, at: &str, c: &Type, rust: &Type) {
        match (c, rust) {
            (Type::Pointer(c_access, c), Type::Pointer(rust_access, rust))
                if c_access == rust_access =>
            {
                self.types(at, c, rust);
            }
            (Type::Array(c, c_length), Type::Array(rust, rust_length))
                if c_length == rust_length =>
            {
                self.types(at, c, rust);
            }
            (Type::Function(c), Type::Function(rust)) => self.signatures(at, c, rust),
            // A callback Rust never gives needs no more than its place.
            (Type::Function(_), Type::Pointer(_, to)) if **to == Type::plain("c_void") => {}
            (Type::Struct(c), Type::Struct(rust)) => self.structs(at, c, rust),
            _ if c == rust => {}
            _ => self
                .found
                .push(format!("{at} is {c} in C and {rust} in Rust")),
        }
    }

    fn structs(&mut self, at: &str, c: &str, rust: &str) {
        if let Some(met) = self.pairs.get(c) {
            if met != rust {
                self.found
                    .push(format!("{at} is {rust}, and {c} is {met} elsewhere"));
            }
            return;
        }
        self.pairs.insert(c.to_owned(), rust.to_owned());
        let sides = (self.c.structs.get(c), self.rust.structs.get(rust));
        match sides {
            (Some(c_fields), Some(rust_fields)) => self.lists(c, c_fields, rust_fields),
            // Neither looks into the other's.
            (None, _) => {}
            (Some(_), None) => self.found.push(format!("{rust} is not #[repr(C)]")),
        }
    }
}

/// Whether two names are one, whatever case its language writes it in. `type` is a word
/// Rust keeps for itself, and a declaration may leave a parameter's name out.
fn same_name(c: &str, rust: &str) -> bool {
    let plain = |name: &str| name.replace('_', "").to_lowercase();
    let c = if c == "type" { "kind" } else { c };
    c.is_empty() || rust.is_empty() || plain(c) == plain(rust)
}

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits in the repository")
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn parsed(rust: &str) -> syn::File {
    syn::parse_file(rust).expect("it is Rust")
}

#[test]
fn each_side_of_a_native_library_describes_the_other() {
    let mut found = Vec::new();
    for binding in BINDINGS {
        let mut header = Header::default();
        for file in binding.c {
            header.read(&text(&repo().join(file)));
        }
        let files: Vec<_> = binding
            .rust
            .iter()
            .map(|file| parsed(&text(&repo().join(file))))
            .collect();
        let rust = rust::read(&files, binding.calls);
        assert!(
            !rust.functions.is_empty(),
            "nothing was read of {}",
            binding.rust[0]
        );
        let differences = differences(&header.side, &rust, binding.calls);
        found.extend(
            differences
                .iter()
                .map(|line| format!("{}: {line}", binding.rust[0])),
        );
    }
    assert!(found.is_empty(), "\n{}", found.join("\n"));
}

/// A library bound without a line in [`BINDINGS`] would be held against nothing.
#[test]
fn every_file_that_calls_c_is_listed() {
    fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder)
            .expect("the folder reads")
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }
    let mut files = Vec::new();
    for krate in std::fs::read_dir(repo().join("crates"))
        .expect("the crates")
        .flatten()
    {
        let folder = krate.path().join("src");
        if folder.is_dir() {
            sources(&folder, &mut files);
        }
    }
    let listed: Vec<PathBuf> = BINDINGS
        .iter()
        .flat_map(|binding| binding.rust)
        .map(|file| repo().join(file))
        .collect();
    for file in files {
        let calls = text(&file)
            .lines()
            .any(|line| line.contains("extern \"C\" {"));
        assert!(
            !calls || listed.contains(&file),
            "{} is not in BINDINGS",
            file.display()
        );
    }
}

/// Two sides that agree, for the test below to put one thing wrong with.
const C: &str = r#"
#define SIDES (3)
#define API __declspec(dllexport)
/* A part; not `struct part { int x; }`. */
typedef struct part {
    uint32_t type;
    float size[SIDES]; // width, height, depth
    const char *name;
} part;
#ifdef __cplusplus
template <typename T> T other(T);
#endif
typedef struct shelf shelf;
typedef int (*sorter)(const part *, const part *);
API int sort_parts(shelf *shelf, const part *parts, size_t count, sorter sorter);
static int own(void) { return 1; }
"#;

const RUST: &str = r#"
#[repr(C)]
struct Part { kind: u32, size: [f32; 3], name: *const c_char }
struct Shelf(());
type Sorter = unsafe extern "C" fn(*const Part, *const Part) -> c_int;
unsafe extern "C" {
    fn sort_parts(shelf: *mut Shelf, parts: *const Part, count: usize, sorter: Option<Sorter>) -> c_int;
}
"#;

fn told(c: &str, rust: &str) -> Vec<String> {
    let mut header = Header::default();
    header.read(c);
    let side = rust::read(&[parsed(rust)], Calls::C);
    differences(&header.side, &side, Calls::C)
}

#[test]
fn one_thing_wrong_is_found_and_named() {
    assert_eq!(told(C, RUST), [""; 0]);
    for (right, wrong, says) in [
        ("kind: u32, ", "", "part: type in C is size in Rust"),
        (
            "[f32; 3]",
            "[f32; 4]",
            "part: size is [f32; 3] in C and [f32; 4] in Rust",
        ),
        (
            "[f32; 3]",
            "[f64; 3]",
            "part: size is f32 in C and f64 in Rust",
        ),
        (", name: *const c_char", "", "part: name is not in Rust"),
        ("c_char }", "c_char, id: u32 }", "part: id is not in C"),
        (
            "*const c_char",
            "*mut c_char",
            "part: name is *const c_char in C and *mut c_char in Rust",
        ),
        ("#[repr(C)]", "", "Part is not #[repr(C)]"),
        (
            "count: usize, ",
            "",
            "sort_parts: count in C is sorter in Rust",
        ),
        (
            "count: usize",
            "count: u32",
            "sort_parts: count is usize in C and u32 in Rust",
        ),
        (
            "*const Part, *const Part)",
            "*const Part)",
            "sort_parts: sorter: one more *const part is not in Rust",
        ),
        (
            "fn sort_parts",
            "fn sort_part",
            "sort_part is called and not there",
        ),
        (
            "struct Shelf",
            "#[repr(C)] struct Box {} struct Shelf",
            "no function reaches Box",
        ),
    ] {
        assert!(RUST.contains(right), "{right}");
        let found = told(C, &RUST.replace(right, wrong));
        assert!(
            found.iter().any(|line| line == says),
            "{wrong:?}: {found:?}"
        );
    }
}
