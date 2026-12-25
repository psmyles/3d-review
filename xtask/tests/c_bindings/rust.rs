//! The Rust half, read with `syn`: the structs marked `#[repr(C)]`, and the functions
//! that cross to C.

use std::collections::BTreeMap;

use syn::{Expr, ForeignItem, GenericArgument, Item, Lit, PathArguments, ReturnType};

use super::{Access, Field, Side, Signature, Type};

/// Which side has the functions, and which calls them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Calls {
    /// Rust calls C: the functions are the ones its `extern "C"` blocks declare.
    C,
    /// C calls Rust: they are the `extern "C"` functions Rust defines.
    Rust,
}

/// What `files` say together: a type in one may be named in another.
pub fn read(files: &[syn::File], calls: Calls) -> Side {
    let items = || files.iter().flat_map(|file| &file.items);
    let mut known = Known::default();
    for item in items() {
        match item {
            Item::Const(item) => known.number(item.ident.to_string(), &item.expr),
            Item::Type(item) => {
                known.aliases.insert(item.ident.to_string(), &item.ty);
            }
            Item::Impl(block) => {
                for item in &block.items {
                    if let (syn::ImplItem::Const(item), syn::Type::Path(of)) =
                        (item, &*block.self_ty)
                    {
                        let of = &of.path.segments.last().expect("a type has a name").ident;
                        known.number(format!("{of}::{}", item.ident), &item.expr);
                    }
                }
            }
            _ => {}
        }
    }

    let mut side = Side::default();
    for item in items() {
        match item {
            Item::Struct(item) if is_repr_c(&item.attrs) => {
                let fields = item.fields.iter().map(|field| {
                    let name = field.ident.as_ref().expect("a field has a name");
                    (name.to_string(), known.read(&field.ty))
                });
                side.structs
                    .insert(item.ident.to_string(), fields.collect());
            }
            Item::ForeignMod(block) if calls == Calls::C => {
                for item in &block.items {
                    if let ForeignItem::Fn(item) = item {
                        side.functions
                            .insert(item.sig.ident.to_string(), known.signature(&item.sig));
                    }
                }
            }
            Item::Fn(item) if calls == Calls::Rust && item.sig.abi.is_some() => {
                side.functions
                    .insert(item.sig.ident.to_string(), known.signature(&item.sig));
            }
            _ => {}
        }
    }
    side
}

fn is_repr_c(attributes: &[syn::Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        attribute.path().is_ident("repr")
            && attribute
                .parse_args::<syn::Path>()
                .is_ok_and(|of| of.is_ident("C"))
    })
}

/// The names a type may use.
#[derive(Default)]
struct Known<'a> {
    numbers: BTreeMap<String, usize>,
    aliases: BTreeMap<String, &'a syn::Type>,
}

impl Known<'_> {
    fn number(&mut self, name: String, value: &Expr) {
        if let Expr::Lit(literal) = value
            && let Lit::Int(number) = &literal.lit
            && let Ok(number) = number.base10_parse()
        {
            self.numbers.insert(name, number);
        }
    }

    fn signature(&self, function: &syn::Signature) -> Signature {
        let takes = function.inputs.iter().map(|input| {
            let syn::FnArg::Typed(input) = input else {
                panic!("{} takes self", function.ident);
            };
            let syn::Pat::Ident(name) = &*input.pat else {
                panic!("{} takes a pattern", function.ident);
            };
            (name.ident.to_string(), self.read(&input.ty))
        });
        Signature {
            takes: takes.collect(),
            gives: self.result(&function.output),
        }
    }

    fn result(&self, output: &ReturnType) -> Type {
        match output {
            ReturnType::Default => Type::plain("c_void"),
            ReturnType::Type(_, is) => self.read(is),
        }
    }

    fn read(&self, is: &syn::Type) -> Type {
        match is {
            syn::Type::Ptr(pointer) => {
                let access = match pointer.mutability {
                    Some(_) => Access::Write,
                    None => Access::Read,
                };
                Type::Pointer(access, Box::new(self.read(&pointer.elem)))
            }
            syn::Type::Array(array) => {
                Type::Array(Box::new(self.read(&array.elem)), self.length(&array.len))
            }
            syn::Type::BareFn(function) => {
                let unnamed = |input: &syn::BareFnArg| -> Field {
                    let name = input.name.as_ref().map(|(name, _)| name.to_string());
                    (name.unwrap_or_default(), self.read(&input.ty))
                };
                Type::Function(Box::new(Signature {
                    takes: function.inputs.iter().map(unnamed).collect(),
                    gives: self.result(&function.output),
                }))
            }
            syn::Type::Path(path) => {
                let last = path.path.segments.last().expect("a type has a name");
                let name = last.ident.to_string();
                match name.as_str() {
                    "c_int" => Type::plain("i32"),
                    "c_uint" => Type::plain("u32"),
                    "c_float" => Type::plain("f32"),
                    "c_void" | "c_char" | "bool" | "u8" | "i32" | "u32" | "i64" | "u64"
                    | "usize" | "f32" | "f64" => Type::plain(&name),
                    // A function that may be absent, which is C's null pointer.
                    "Option" => match &last.arguments {
                        PathArguments::AngleBracketed(of) => match of.args.first() {
                            Some(GenericArgument::Type(of)) => self.read(of),
                            _ => panic!("an Option of no type"),
                        },
                        _ => panic!("an Option of nothing"),
                    },
                    _ => match self.aliases.get(&name) {
                        Some(alias) => self.read(alias),
                        None => Type::Struct(name),
                    },
                }
            }
            _ => panic!("a type C has no word for"),
        }
    }

    fn length(&self, length: &Expr) -> usize {
        match length {
            Expr::Lit(literal) => match &literal.lit {
                Lit::Int(number) => number.base10_parse().expect("a length"),
                _ => panic!("an array's length is a number"),
            },
            Expr::Path(path) => {
                let names: Vec<String> = path
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect();
                let full = names[names.len().saturating_sub(2)..].join("::");
                let last = names.last().and_then(|name| self.numbers.get(name));
                let number = self.numbers.get(&full).or(last);
                *number.unwrap_or_else(|| panic!("{} is no number here", names.join("::")))
            }
            _ => panic!("an array's length is a number or the name of one"),
        }
    }
}
