//! The C half: a reader of as much C as a header of plain structs, enums, constants
//! and functions is written in. What it does not know it stops at, by name.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{Access, Field, Side, Signature, Type};

/// What the files read so far declare.
#[derive(Default)]
pub struct Header {
    pub side: Side,
    /// A `typedef` that names no struct of its own: a function pointer, or an enum.
    aliases: BTreeMap<String, Type>,
    /// Every `#define` and enum constant that is a number, for the arrays sized by one.
    numbers: BTreeMap<String, usize>,
    /// Macros that are no part of a type: `XATLAS_API` and the like.
    marks: BTreeSet<String>,
}

impl Header {
    /// Read `text`, which may use what the files before it declare.
    pub fn read(&mut self, text: &str) {
        let mut tokens = self.tokens(text);
        while let Some(first) = tokens.0.front().cloned() {
            let body = |at: usize| tokens.0.get(at).is_some_and(|token| token == "{");
            match first.as_str() {
                "typedef" => {
                    tokens.next();
                    self.typedef(&mut tokens);
                }
                "struct" if body(2) => {
                    tokens.next();
                    let name = tokens.next();
                    self.fields(&name, &mut tokens);
                }
                "enum" if body(1) || body(2) => {
                    tokens.next();
                    self.constants(&mut tokens);
                }
                // One file's own.
                "static" => {}
                _ => {
                    let (name, gives) = self.typed(&mut tokens);
                    if tokens.peek() == "(" {
                        let takes = self.parameters(&mut tokens);
                        self.side.functions.insert(name, Signature { takes, gives });
                    }
                }
            }
            tokens.finish();
        }
    }

    fn typedef(&mut self, tokens: &mut Tokens) {
        let record = tokens.peek() == "struct";
        if !record && tokens.peek() != "enum" {
            let (name, is) = self.typed(tokens);
            self.aliases.insert(name, is);
            return;
        }
        tokens.next();
        if tokens.0.get(1).is_some_and(|token| token == "{") {
            tokens.next();
        }
        if !record {
            self.constants(tokens);
            self.aliases.insert(tokens.next(), Type::plain("i32"));
        } else if tokens.peek() == "{" {
            // Its name comes after its fields.
            let after = tokens.after_block();
            let name = tokens.0[after].clone();
            self.fields(&name, tokens);
        }
        // Otherwise a struct only its own side sees into.
    }

    fn fields(&mut self, name: &str, tokens: &mut Tokens) {
        let mut fields = Vec::new();
        tokens.expect("{");
        while !tokens.take("}") {
            fields.push(self.typed(tokens));
            tokens.expect(";");
        }
        self.side.structs.insert(name.to_owned(), fields);
    }

    /// The constants of an enum, for the ones that are numbers.
    fn constants(&mut self, tokens: &mut Tokens) {
        if tokens.peek() != "{" {
            tokens.next();
        }
        tokens.expect("{");
        let mut next = Some(0);
        while !tokens.take("}") {
            let name = tokens.next();
            if tokens.take("=") {
                let mut value = Vec::new();
                while tokens.peek() != "," && tokens.peek() != "}" {
                    value.push(tokens.next());
                }
                next = match value.as_slice() {
                    [value] => value.parse().ok(),
                    _ => None,
                };
            }
            if let Some(value) = next {
                self.numbers.insert(name, value);
            }
            next = next.map(|value| value + 1);
            tokens.take(",");
        }
    }

    fn parameters(&self, tokens: &mut Tokens) -> Vec<Field> {
        let mut parameters = Vec::new();
        tokens.expect("(");
        while !tokens.take(")") {
            parameters.push(self.typed(tokens));
            tokens.take(",");
        }
        // `(void)` takes nothing.
        parameters.retain(|(_, is)| *is != Type::plain("c_void"));
        parameters
    }

    /// A type and the name declared with it, empty for none: `const char *name`,
    /// `float size[3]`, `int (*done)(void *)`.
    fn typed(&self, tokens: &mut Tokens) -> Field {
        let mut constant = false;
        let mut words: Vec<String> = Vec::new();
        loop {
            let more = matches!(
                words.last().map(String::as_str),
                None | Some("signed" | "unsigned")
            );
            match tokens.peek() {
                "const" => constant = true,
                "struct" | "enum" => {}
                _ if more && tokens.at_word() => words.push(tokens.peek().to_owned()),
                _ => break,
            }
            tokens.next();
        }
        let mut is = self.named(&words.join(" "));
        while tokens.take("*") {
            let access = if constant {
                Access::Read
            } else {
                Access::Write
            };
            is = Type::Pointer(access, Box::new(is));
            constant = tokens.take("const");
        }
        if tokens.peek() == "(" && tokens.0.get(1).is_some_and(|token| token == "*") {
            tokens.next();
            tokens.next();
            let name = tokens.word();
            tokens.expect(")");
            let takes = self.parameters(tokens);
            let function = Signature { takes, gives: is };
            return (name, Type::Function(Box::new(function)));
        }
        let name = tokens.word();
        let mut lengths = Vec::new();
        while tokens.take("[") {
            let length = tokens.next();
            let known = self.numbers.get(&length).copied();
            lengths.push(known.or_else(|| length.parse().ok()).unwrap_or_else(|| {
                panic!("{name} is an array of {length}, which is no number here")
            }));
            tokens.expect("]");
        }
        for length in lengths.into_iter().rev() {
            is = Type::Array(Box::new(is), length);
        }
        (name, is)
    }

    fn named(&self, name: &str) -> Type {
        Type::plain(match name {
            "void" => "c_void",
            "bool" => "bool",
            "char" => "c_char",
            "signed char" => "i8",
            "uint8_t" | "unsigned char" => "u8",
            "int" | "int32_t" => "i32",
            "unsigned int" | "uint32_t" => "u32",
            "int64_t" => "i64",
            "uint64_t" => "u64",
            "size_t" => "usize",
            "float" => "f32",
            "double" => "f64",
            "..." => "...",
            _ => {
                let alias = self.aliases.get(name).cloned();
                return alias.unwrap_or_else(|| Type::Struct(name.to_owned()));
            }
        })
    }

    /// `text` in tokens, without its comments, its directives and what it says to C++
    /// alone.
    fn tokens(&mut self, text: &str) -> Tokens {
        let text = without_comments(text);
        let mut tokens = VecDeque::new();
        // One entry per `#if` the line is in: whether the branch is C++'s.
        let mut conditions: Vec<bool> = Vec::new();
        for line in text.replace("\\\n", " ").lines() {
            let Some(directive) = line.trim_start().strip_prefix('#') else {
                if !conditions.contains(&true) {
                    tokens.extend(split(line).filter(|token| !self.marks.contains(token)));
                }
                continue;
            };
            let (word, rest) = directive
                .split_once(char::is_whitespace)
                .unwrap_or((directive, ""));
            match word {
                "if" | "ifdef" => conditions.push(rest.contains("__cplusplus")),
                "ifndef" => conditions.push(false),
                "else" => {
                    if let Some(last) = conditions.last_mut() {
                        *last = false;
                    }
                }
                "endif" => {
                    conditions.pop();
                }
                "define" => {
                    let (name, value) = rest
                        .trim()
                        .split_once(char::is_whitespace)
                        .unwrap_or((rest, ""));
                    match value.trim().trim_matches(['(', ')']).parse() {
                        Ok(number) => drop(self.numbers.insert(name.to_owned(), number)),
                        Err(_) => drop(self.marks.insert(name.trim().to_owned())),
                    }
                }
                _ => {}
            }
        }
        Tokens(tokens)
    }
}

/// `text` with a space for each comment.
fn without_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('/') {
        let (before, comment) = rest.split_at(start);
        out.push_str(before);
        let end = if comment.starts_with("/*") {
            comment.find("*/").map_or(comment.len(), |end| end + 2)
        } else if comment.starts_with("//") {
            comment.find('\n').unwrap_or(comment.len())
        } else {
            out.push('/');
            rest = &comment[1..];
            continue;
        };
        out.push(' ');
        rest = &comment[end..];
    }
    out + rest
}

/// The tokens of one line: words, `...`, and every other mark on its own.
fn split(line: &str) -> impl Iterator<Item = String> {
    let mut rest = line.trim_start();
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let length = if rest.starts_with("...") {
            3
        } else if word(first) {
            rest.find(|c| !word(c)).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let (token, after) = rest.split_at(length);
        rest = after.trim_start();
        Some(token.to_owned())
    })
}

struct Tokens(VecDeque<String>);

impl Tokens {
    fn peek(&self) -> &str {
        self.0.front().map_or("", String::as_str)
    }

    fn next(&mut self) -> String {
        self.0.pop_front().expect("the declaration goes on")
    }

    fn take(&mut self, token: &str) -> bool {
        let there = self.peek() == token;
        if there {
            self.next();
        }
        there
    }

    fn expect(&mut self, token: &str) {
        let found = self.peek().to_owned();
        assert!(self.take(token), "`{token}` belongs where `{found}` is");
    }

    fn at_word(&self) -> bool {
        let first = self.peek().chars().next();
        first.is_some_and(|c| c.is_alphabetic() || c == '_') || self.peek() == "..."
    }

    /// The word that is next, or none.
    fn word(&mut self) -> String {
        if self.at_word() {
            self.next()
        } else {
            String::new()
        }
    }

    /// Where the block that starts here is over.
    fn after_block(&self) -> usize {
        let mut depth = 0;
        for (at, token) in self.0.iter().enumerate() {
            match token.as_str() {
                "{" => depth += 1,
                "}" => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return at + 1;
            }
        }
        panic!("a block is not closed");
    }

    /// Past the end of the declaration: its `;`, or its body.
    fn finish(&mut self) {
        while !self.0.is_empty() {
            if self.peek() == "{" {
                let after = self.after_block();
                self.0.drain(..after);
                // A list of values goes on to its `;`, a function's body does not.
                if self.peek() != ";" {
                    return;
                }
            }
            if self.next() == ";" {
                return;
            }
        }
    }
}
