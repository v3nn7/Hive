// SPDX-License-Identifier: MPL-2.0
//! Lightweight, deterministic syntax coloring for inline drone diffs.
//!
//! The tokenizer is intentionally stateless: each diff line is classified on its
//! own. Unterminated strings and block comments extend to the end of the line,
//! while block comments that close on the same line hand control back to code.

use crate::hive_theme::{AMBER, GREEN, RED, TEXT_MUTED, TEXT_PRIMARY};

/// Broad syntax role used to color a piece of a diff line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffSyntaxKind {
    Plain,
    Keyword,
    String,
    Number,
    Comment,
    Type,
    Function,
}

/// A lossless piece of a diff line and its syntax role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffSyntaxToken {
    pub text: String,
    pub kind: DiffSyntaxKind,
}

/// Return a Hive-compatible RGB color for a syntax role.
///
/// The blue and purple accents are chosen to retain at least WCAG AA contrast
/// against the editor background (`#0d0e11`), like the shared theme colors.
pub fn syntax_color(kind: DiffSyntaxKind) -> u32 {
    match kind {
        DiffSyntaxKind::Plain => TEXT_PRIMARY,
        DiffSyntaxKind::Keyword => AMBER,
        DiffSyntaxKind::String => GREEN,
        DiffSyntaxKind::Number => RED,
        DiffSyntaxKind::Comment => TEXT_MUTED,
        DiffSyntaxKind::Type => 0x60a5fa,
        DiffSyntaxKind::Function => 0xc084fc,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Language {
    Rust,
    TypeScript,
    Python,
    Json,
    Shell,
    Markdown,
}

/// Tokenize one diff line without changing, trimming, or normalizing its text.
///
/// Language selection is based only on the final, case-insensitive file
/// extension. Unknown extensions produce one plain token (or no tokens for an
/// empty line). Concatenating token text always reproduces `line` exactly.
pub fn tokenize_diff_line(line: &str, file_path: &str) -> Vec<DiffSyntaxToken> {
    if line.is_empty() {
        return Vec::new();
    }

    match language_for_path(file_path) {
        Some(Language::Markdown) => tokenize_markdown(line),
        Some(language) => tokenize_code(line, language),
        None => vec![DiffSyntaxToken {
            text: line.to_owned(),
            kind: DiffSyntaxKind::Plain,
        }],
    }
}

fn language_for_path(file_path: &str) -> Option<Language> {
    let name = file_path.rsplit(['/', '\\']).next().unwrap_or(file_path);
    let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();

    match extension.as_str() {
        "rs" => Some(Language::Rust),
        "ts" | "tsx" | "js" | "jsx" | "mts" | "cts" | "mjs" | "cjs" => Some(Language::TypeScript),
        "py" | "pyw" | "pyi" => Some(Language::Python),
        "json" | "jsonc" => Some(Language::Json),
        "sh" | "bash" | "zsh" | "fish" | "ksh" => Some(Language::Shell),
        "md" | "markdown" | "mdown" | "mkd" => Some(Language::Markdown),
        _ => None,
    }
}

fn tokenize_code(line: &str, language: Language) -> Vec<DiffSyntaxToken> {
    let mut tokens = Vec::new();
    let bytes = line.as_bytes();
    let mut index = 0;

    while index < bytes.len() {
        if let Some(end) = block_comment_end(line, index, language) {
            push_token(&mut tokens, &line[index..end], DiffSyntaxKind::Comment);
            index = end;
            continue;
        }

        if is_line_comment(line, index, language) {
            push_token(&mut tokens, &line[index..], DiffSyntaxKind::Comment);
            break;
        }

        if let Some(end) = string_token_end(line, index, language) {
            push_token(&mut tokens, &line[index..end], DiffSyntaxKind::String);
            index = end;
            continue;
        }

        if language == Language::Shell {
            if let Some(end) = shell_variable_end(line, index) {
                push_token(&mut tokens, &line[index..end], DiffSyntaxKind::Type);
                index = end;
                continue;
            }
        }

        if bytes[index].is_ascii_digit()
            || (bytes[index] == b'.' && bytes.get(index + 1).is_some_and(u8::is_ascii_digit))
        {
            let end = number_end(line, index);
            push_token(&mut tokens, &line[index..end], DiffSyntaxKind::Number);
            index = end;
            continue;
        }

        if let Some((end, identifier)) = identifier_at(line, index) {
            let kind = classify_identifier(line, end, identifier, language);
            push_token(&mut tokens, identifier, kind);
            index = end;
            continue;
        }

        let end = next_char_end(line, index);
        push_token(&mut tokens, &line[index..end], DiffSyntaxKind::Plain);
        index = end;
    }

    tokens
}

fn classify_identifier(
    line: &str,
    end: usize,
    identifier: &str,
    language: Language,
) -> DiffSyntaxKind {
    if is_type(identifier, language) {
        DiffSyntaxKind::Type
    } else if is_keyword(identifier, language) {
        DiffSyntaxKind::Keyword
    } else if looks_like_call(line, end, language) {
        DiffSyntaxKind::Function
    } else {
        DiffSyntaxKind::Plain
    }
}

fn is_keyword(identifier: &str, language: Language) -> bool {
    match language {
        Language::Rust => matches!(
            identifier,
            "as" | "async"
                | "await"
                | "break"
                | "const"
                | "continue"
                | "crate"
                | "dyn"
                | "else"
                | "enum"
                | "extern"
                | "false"
                | "fn"
                | "for"
                | "if"
                | "impl"
                | "in"
                | "let"
                | "loop"
                | "match"
                | "mod"
                | "move"
                | "mut"
                | "pub"
                | "ref"
                | "return"
                | "self"
                | "Self"
                | "static"
                | "struct"
                | "super"
                | "trait"
                | "true"
                | "type"
                | "union"
                | "unsafe"
                | "use"
                | "where"
                | "while"
                | "abstract"
                | "become"
                | "box"
                | "do"
                | "final"
                | "macro"
                | "override"
                | "priv"
                | "typeof"
                | "unsized"
                | "virtual"
                | "yield"
                | "try"
                | "gen"
        ),
        Language::TypeScript => matches!(
            identifier,
            "as" | "asserts"
                | "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "debugger"
                | "declare"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "export"
                | "extends"
                | "false"
                | "finally"
                | "for"
                | "from"
                | "function"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "infer"
                | "instanceof"
                | "interface"
                | "is"
                | "keyof"
                | "let"
                | "module"
                | "namespace"
                | "never"
                | "new"
                | "null"
                | "package"
                | "private"
                | "protected"
                | "public"
                | "readonly"
                | "return"
                | "satisfies"
                | "static"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "type"
                | "typeof"
                | "undefined"
                | "var"
                | "void"
                | "while"
                | "with"
                | "yield"
        ),
        Language::Python => matches!(
            identifier,
            "False"
                | "None"
                | "True"
                | "and"
                | "as"
                | "assert"
                | "async"
                | "await"
                | "break"
                | "case"
                | "class"
                | "continue"
                | "def"
                | "del"
                | "elif"
                | "else"
                | "except"
                | "finally"
                | "for"
                | "from"
                | "global"
                | "if"
                | "import"
                | "in"
                | "is"
                | "lambda"
                | "match"
                | "nonlocal"
                | "not"
                | "or"
                | "pass"
                | "raise"
                | "return"
                | "try"
                | "while"
                | "with"
                | "yield"
        ),
        Language::Json => matches!(identifier, "true" | "false" | "null"),
        Language::Shell => matches!(
            identifier,
            "if" | "then"
                | "elif"
                | "else"
                | "fi"
                | "for"
                | "while"
                | "until"
                | "do"
                | "done"
                | "case"
                | "esac"
                | "in"
                | "function"
                | "select"
                | "coproc"
                | "time"
                | "export"
                | "local"
                | "readonly"
                | "declare"
                | "typeset"
                | "set"
                | "unset"
                | "alias"
                | "unalias"
                | "source"
        ),
        Language::Markdown => false,
    }
}

fn is_type(identifier: &str, language: Language) -> bool {
    match language {
        Language::Rust => matches!(
            identifier,
            "bool"
                | "char"
                | "str"
                | "String"
                | "Vec"
                | "Box"
                | "Option"
                | "Result"
                | "Rc"
                | "Arc"
                | "RefCell"
                | "Cell"
                | "HashMap"
                | "HashSet"
                | "BTreeMap"
                | "BTreeSet"
                | "VecDeque"
                | "Path"
                | "PathBuf"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "f32"
                | "f64"
        ),
        Language::TypeScript => matches!(
            identifier,
            "any"
                | "unknown"
                | "never"
                | "number"
                | "string"
                | "boolean"
                | "symbol"
                | "bigint"
                | "object"
                | "void"
                | "undefined"
                | "Array"
                | "ReadonlyArray"
                | "Record"
                | "Partial"
                | "Required"
                | "Readonly"
                | "Pick"
                | "Omit"
                | "Exclude"
                | "Extract"
                | "NonNullable"
                | "Promise"
                | "Map"
                | "Set"
                | "WeakMap"
                | "WeakSet"
                | "Date"
                | "RegExp"
                | "Error"
                | "String"
                | "Number"
                | "Boolean"
        ),
        Language::Python => matches!(
            identifier,
            "int"
                | "float"
                | "complex"
                | "bool"
                | "str"
                | "bytes"
                | "bytearray"
                | "list"
                | "dict"
                | "set"
                | "frozenset"
                | "tuple"
                | "object"
                | "type"
                | "Any"
                | "Optional"
                | "Union"
                | "List"
                | "Dict"
                | "Set"
                | "Tuple"
                | "Sequence"
                | "Mapping"
                | "Iterable"
                | "Iterator"
                | "Callable"
        ),
        Language::Json | Language::Shell | Language::Markdown => false,
    }
}

fn looks_like_call(line: &str, end: usize, language: Language) -> bool {
    let bytes = line.as_bytes();
    let mut next = skip_horizontal_space(line, end);
    if next >= bytes.len() {
        return false;
    }

    if language == Language::Shell && bytes[next] == b'(' {
        next = skip_horizontal_space(line, next + 1);
        return bytes.get(next) == Some(&b')');
    }

    if bytes[next] == b'(' {
        return true;
    }

    // Rust macros are call-like highlights (`println!`, `assert!`, `vec!`).
    language == Language::Rust
        && bytes[next] == b'!'
        && bytes
            .get(next + 1)
            .is_some_and(|next| matches!(next, b'(' | b'[' | b'{'))
}

fn block_comment_end(line: &str, start: usize, language: Language) -> Option<usize> {
    if !matches!(language, Language::Rust | Language::TypeScript)
        || !line[start..].starts_with("/*")
    {
        return None;
    }

    let bytes = line.as_bytes();
    let mut index = start + 2;
    let mut depth = 1usize;

    while index < bytes.len() {
        if line[index..].starts_with("/*") {
            if language == Language::Rust {
                depth += 1;
            }
            index += 2;
        } else if line[index..].starts_with("*/") {
            depth -= 1;
            index += 2;
            if depth == 0 {
                return Some(index);
            }
        } else {
            index = next_char_end(line, index);
        }
    }

    Some(line.len())
}

fn is_line_comment(line: &str, start: usize, language: Language) -> bool {
    match language {
        Language::Rust | Language::TypeScript => line[start..].starts_with("//"),
        Language::Python => line.as_bytes()[start] == b'#',
        Language::Shell => {
            line.as_bytes()[start] == b'#'
                && (start == 0
                    || line.as_bytes()[start - 1].is_ascii_whitespace()
                    || matches!(line.as_bytes()[start - 1], b';' | b'|' | b'&' | b'(' | b')'))
        }
        Language::Json | Language::Markdown => false,
    }
}

fn string_token_end(line: &str, start: usize, language: Language) -> Option<usize> {
    match language {
        Language::Rust => rust_string_token_end(line, start),
        Language::TypeScript => {
            let quote = line.as_bytes()[start];
            if matches!(quote, b'\'' | b'"' | b'`') {
                Some(quoted_string_end(line, start, quote as char, true, 1))
            } else {
                None
            }
        }
        Language::Python => python_string_token_end(line, start),
        Language::Json => {
            if line.as_bytes()[start] == b'"' {
                Some(quoted_string_end(line, start, '"', true, 1))
            } else {
                None
            }
        }
        Language::Shell => {
            let quote = line.as_bytes()[start];
            if quote == b'\'' {
                Some(quoted_string_end(line, start, '\'', false, 1))
            } else if quote == b'"' {
                Some(quoted_string_end(line, start, '"', true, 1))
            } else {
                None
            }
        }
        Language::Markdown => None,
    }
}

fn rust_string_token_end(line: &str, start: usize) -> Option<usize> {
    let bytes = line.as_bytes();

    if let Some(end) = rust_raw_string_end(line, start) {
        return Some(end);
    }

    let prefix_end = if bytes[start] == b'b' || bytes[start] == b'c' {
        start + 1
    } else {
        start
    };
    if prefix_end < bytes.len() && bytes[prefix_end] == b'"' {
        return Some(quoted_string_end(line, prefix_end, '"', true, 1));
    }

    if bytes[start] == b'\'' {
        return rust_char_literal_end(line, start);
    }

    None
}

fn rust_raw_string_end(line: &str, start: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut prefix_end = start;

    if bytes.get(start) == Some(&b'r') {
        prefix_end += 1;
    } else if (bytes.get(start) == Some(&b'b') || bytes.get(start) == Some(&b'c'))
        && bytes.get(start + 1) == Some(&b'r')
    {
        prefix_end += 2;
    } else {
        return None;
    }

    let mut hashes = 0usize;
    while bytes.get(prefix_end + hashes) == Some(&b'#') {
        hashes += 1;
    }
    if bytes.get(prefix_end + hashes) != Some(&b'"') {
        return None;
    }

    let mut index = prefix_end + hashes + 1;
    while index < bytes.len() {
        if bytes[index] == b'"' {
            let after = index + 1;
            let mut closing_hashes = 0usize;
            while bytes.get(after + closing_hashes) == Some(&b'#') {
                closing_hashes += 1;
            }
            if closing_hashes == hashes {
                return Some(after + closing_hashes);
            }
        }
        index = next_char_end(line, index);
    }

    Some(line.len())
}

fn rust_char_literal_end(line: &str, start: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut index = start + 1;
    if index >= bytes.len() {
        return None;
    }

    if bytes[index] == b'\\' {
        index += 1;
        if index >= bytes.len() {
            return None;
        }
        if bytes[index] == b'u' && bytes.get(index + 1) == Some(&b'{') {
            index += 2;
            while index < bytes.len() && bytes[index] != b'}' {
                index = next_char_end(line, index);
            }
            if index >= bytes.len() {
                return None;
            }
        }
        index = next_char_end(line, index);
    } else {
        index = next_char_end(line, index);
    }

    if bytes.get(index) == Some(&b'\'') {
        Some(index + 1)
    } else {
        None
    }
}

fn python_string_token_end(line: &str, start: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut prefix_end = start;
    while prefix_end < bytes.len()
        && prefix_end - start < 2
        && matches!(
            bytes[prefix_end],
            b'r' | b'R' | b'u' | b'U' | b'b' | b'B' | b'f' | b'F'
        )
    {
        prefix_end += 1;
    }

    if prefix_end > start && matches!(bytes.get(prefix_end), Some(b'\'') | Some(b'"')) {
        let quote = bytes[prefix_end] as char;
        let width = if line.as_bytes()[prefix_end..].starts_with(&[quote as u8; 3]) {
            3
        } else {
            1
        };
        return Some(quoted_string_end(line, prefix_end, quote, true, width));
    }

    let quote = bytes[start];
    if matches!(quote, b'\'' | b'"') {
        let width = if line.as_bytes()[start..].starts_with(&[quote; 3]) {
            3
        } else {
            1
        };
        return Some(quoted_string_end(line, start, quote as char, true, width));
    }

    None
}

fn quoted_string_end(line: &str, start: usize, quote: char, escapes: bool, width: usize) -> usize {
    let bytes = line.as_bytes();
    let quote_byte = quote as u8;
    let mut index = start + width;

    while index < bytes.len() {
        if width == 3 && bytes[index..].starts_with(&[quote_byte; 3]) {
            return index + 3;
        }
        if width == 1 && bytes[index] == quote_byte {
            return index + 1;
        }
        if escapes && bytes[index] == b'\\' {
            index += 1;
            if index >= bytes.len() {
                return line.len();
            }
        }
        index = next_char_end(line, index);
    }

    line.len()
}

fn number_end(line: &str, start: usize) -> usize {
    let bytes = line.as_bytes();
    let mut index = start;

    if bytes[index] == b'0' && matches!(bytes.get(index + 1), Some(b'x' | b'X')) {
        index += 2;
        while bytes
            .get(index)
            .is_some_and(|byte| byte.is_ascii_hexdigit() || *byte == b'_')
        {
            index += 1;
        }
        return number_suffix_end(line, index);
    }
    if bytes[index] == b'0' && matches!(bytes.get(index + 1), Some(b'o' | b'O')) {
        index += 2;
        while bytes
            .get(index)
            .is_some_and(|byte| matches!(*byte, b'0'..=b'7' | b'_'))
        {
            index += 1;
        }
        return number_suffix_end(line, index);
    }
    if bytes[index] == b'0' && matches!(bytes.get(index + 1), Some(b'b' | b'B')) {
        index += 2;
        while bytes
            .get(index)
            .is_some_and(|byte| matches!(*byte, b'0' | b'1' | b'_'))
        {
            index += 1;
        }
        return number_suffix_end(line, index);
    }

    if bytes[index] == b'.' {
        index += 1;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
    } else {
        while bytes
            .get(index)
            .is_some_and(|byte| byte.is_ascii_digit() || *byte == b'_')
        {
            index += 1;
        }
        if bytes.get(index) == Some(&b'.') && bytes.get(index + 1).is_some_and(u8::is_ascii_digit) {
            index += 1;
            while bytes.get(index).is_some_and(u8::is_ascii_digit) {
                index += 1;
            }
        }
    }

    if matches!(bytes.get(index), Some(b'e' | b'E')) {
        let mut exponent_end = index + 1;
        if matches!(bytes.get(exponent_end), Some(b'+' | b'-')) {
            exponent_end += 1;
        }
        if bytes.get(exponent_end).is_some_and(u8::is_ascii_digit) {
            index = exponent_end;
            while bytes.get(index).is_some_and(u8::is_ascii_digit) {
                index += 1;
            }
        }
    }

    number_suffix_end(line, index)
}

fn number_suffix_end(line: &str, mut index: usize) -> usize {
    let bytes = line.as_bytes();
    while bytes
        .get(index)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        index += 1;
    }
    index
}

fn shell_variable_end(line: &str, start: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    if bytes[start] != b'$' {
        return None;
    }

    let mut index = start + 1;
    if bytes.get(index) == Some(&b'{') {
        index += 1;
        while index < bytes.len() && bytes[index] != b'}' {
            index = next_char_end(line, index);
        }
        return Some(if index < bytes.len() {
            index + 1
        } else {
            line.len()
        });
    }

    if bytes.get(index).is_some_and(|byte| {
        byte.is_ascii_digit() || matches!(byte, b'?' | b'@' | b'#' | b'$' | b'!' | b'*')
    }) {
        return Some(index + 1);
    }

    if let Some((end, _)) = identifier_at(line, index) {
        return Some(end);
    }

    None
}

fn tokenize_markdown(line: &str) -> Vec<DiffSyntaxToken> {
    let first = skip_horizontal_space(line, 0);
    let trimmed = &line[first..];

    if is_markdown_heading(trimmed)
        || trimmed.starts_with("```")
        || trimmed.starts_with("~~~")
        || is_setext_underline(trimmed)
    {
        return vec![DiffSyntaxToken {
            text: line.to_owned(),
            kind: DiffSyntaxKind::Keyword,
        }];
    }

    let mut tokens = Vec::new();
    let bytes = line.as_bytes();
    let mut index = 0;

    while index < bytes.len() {
        if line[index..].starts_with("<!--") {
            let end = line[index + 4..]
                .find("-->")
                .map_or(line.len(), |offset| index + 4 + offset + 3);
            push_token(&mut tokens, &line[index..end], DiffSyntaxKind::Comment);
            index = end;
            continue;
        }

        if bytes[index] == b'`' {
            let width = count_run(bytes, index, b'`');
            let content_start = index + width;
            let mut search = content_start;
            let mut end = line.len();
            while search < bytes.len() {
                if bytes[search] == b'`' {
                    let closing_width = count_run(bytes, search, b'`');
                    if closing_width == width {
                        end = search + closing_width;
                        break;
                    }
                    search += closing_width;
                } else {
                    search = next_char_end(line, search);
                }
            }
            push_token(&mut tokens, &line[index..end], DiffSyntaxKind::String);
            index = end;
            continue;
        }

        if bytes[index] == b'[' {
            if let Some((label_end, link_end)) = markdown_link_end(line, index) {
                push_token(&mut tokens, &line[index..label_end], DiffSyntaxKind::Type);
                push_token(
                    &mut tokens,
                    &line[label_end..link_end],
                    DiffSyntaxKind::Function,
                );
                index = link_end;
                continue;
            }
        }

        if bytes[index] == b'<' {
            if let Some(end) = markdown_autolink_end(line, index) {
                push_token(&mut tokens, &line[index..end], DiffSyntaxKind::Function);
                index = end;
                continue;
            }
        }

        let end = next_char_end(line, index);
        push_token(&mut tokens, &line[index..end], DiffSyntaxKind::Plain);
        index = end;
    }

    tokens
}

fn is_markdown_heading(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut hashes = 0usize;
    while bytes.get(hashes) == Some(&b'#') && hashes < 6 {
        hashes += 1;
    }
    hashes > 0
        && hashes == bytes.iter().take_while(|byte| **byte == b'#').count()
        && (hashes == bytes.len() || bytes[hashes].is_ascii_whitespace())
}

fn is_setext_underline(line: &str) -> bool {
    let Some(first) = line.chars().next() else {
        return false;
    };
    line.len() >= 3 && matches!(first, '=' | '-') && line.chars().all(|ch| ch == first)
}

fn markdown_link_end(line: &str, start: usize) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut index = start + 1;

    while index < bytes.len() {
        if bytes[index] == b'\\' {
            index = next_char_end(line, index + 1);
            continue;
        }
        if bytes[index] == b']' {
            let label_end = index + 1;
            if bytes.get(label_end) != Some(&b'(') {
                return None;
            }
            let mut depth = 1usize;
            index = label_end + 1;
            while index < bytes.len() {
                match bytes[index] {
                    b'\\' => {
                        index = next_char_end(line, index + 1);
                        continue;
                    }
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some((label_end, index + 1));
                        }
                    }
                    _ => {}
                }
                index = next_char_end(line, index);
            }
            return None;
        }
        index = next_char_end(line, index);
    }

    None
}

fn markdown_autolink_end(line: &str, start: usize) -> Option<usize> {
    if !line[start..].starts_with('<') {
        return None;
    }
    let end = line[start + 1..].find('>')? + start + 1;
    let target = &line[start + 1..end];
    if target.contains("://") || target.contains('@') || target.starts_with("mailto:") {
        Some(end + 1)
    } else {
        None
    }
}

fn identifier_at(line: &str, start: usize) -> Option<(usize, &str)> {
    let mut chars = line[start..].char_indices();
    let (_, first) = chars.next()?;
    if !identifier_start(first) {
        return None;
    }

    let mut end = start + first.len_utf8();
    for (offset, ch) in chars {
        if !identifier_continue(ch) {
            break;
        }
        end = start + offset + ch.len_utf8();
    }

    Some((end, &line[start..end]))
}

fn identifier_start(ch: char) -> bool {
    ch == '_' || ch.is_alphabetic()
}

fn identifier_continue(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

fn skip_horizontal_space(line: &str, mut index: usize) -> usize {
    let bytes = line.as_bytes();
    while matches!(bytes.get(index), Some(b' ' | b'\t')) {
        index += 1;
    }
    index
}

fn next_char_end(line: &str, index: usize) -> usize {
    line[index..]
        .chars()
        .next()
        .map_or(line.len(), |ch| index + ch.len_utf8())
}

fn count_run(bytes: &[u8], start: usize, byte: u8) -> usize {
    let mut end = start;
    while bytes.get(end) == Some(&byte) {
        end += 1;
    }
    end - start
}

fn push_token(tokens: &mut Vec<DiffSyntaxToken>, text: &str, kind: DiffSyntaxKind) {
    if text.is_empty() {
        return;
    }
    if let Some(previous) = tokens.last_mut() {
        if previous.kind == kind {
            previous.text.push_str(text);
            return;
        }
    }
    tokens.push(DiffSyntaxToken {
        text: text.to_owned(),
        kind,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokenize(line: &str, path: &str) -> Vec<DiffSyntaxToken> {
        tokenize_diff_line(line, path)
    }

    fn assert_has_token(tokens: &[DiffSyntaxToken], text: &str, kind: DiffSyntaxKind) {
        assert!(
            tokens
                .iter()
                .any(|token| token.text == text && token.kind == kind),
            "expected {kind:?} token {text:?} in {tokens:#?}"
        );
    }

    fn assert_preserved(line: &str, path: &str) {
        let actual: String = tokenize(line, path)
            .into_iter()
            .map(|token| token.text)
            .collect();
        assert_eq!(actual, line, "tokenization lost text for {path:?}");
    }

    #[test]
    fn empty_input_has_no_tokens_for_any_language() {
        for path in [
            "src/lib.rs",
            "src/view.tsx",
            "script.py",
            "data.json",
            "run.sh",
            "README.md",
            "unknown.xyz",
            "",
        ] {
            assert!(tokenize("", path).is_empty(), "path: {path}");
        }
    }

    #[test]
    fn preserves_every_character_and_unicode_across_languages() {
        let cases = [
            ("\tπ = 1_000; /* μ */\r", "src/lib.rs"),
            ("const café = `🦀 ${name}`; // λ\n", "src/view.ts"),
            ("def λ(値: int = 0):  # π\n", "scripts/tool.py"),
            (
                "{\"🐝\": \"https://example.test/a//b\", \"n\": -1.5e+2}",
                "data.json",
            ),
            ("printf '%s\\n' \"$HOME\" # 日本語", "scripts/run.sh"),
            (
                "# Héading\n\nUse `café` and [docs](https://example.test/π)",
                "README.md",
            ),
            ("unknown π = \"🦀\";", "file.unknown"),
        ];
        for (line, path) in cases {
            assert_preserved(line, path);
        }
    }

    #[test]
    fn classifies_rust_keywords_types_numbers_and_line_comments() {
        let tokens = tokenize("let mut total: u32 = 0x2A; // 99", "src/lib.rs");
        assert_has_token(&tokens, "let", DiffSyntaxKind::Keyword);
        assert_has_token(&tokens, "mut", DiffSyntaxKind::Keyword);
        assert_has_token(&tokens, "u32", DiffSyntaxKind::Type);
        assert_has_token(&tokens, "0x2A", DiffSyntaxKind::Number);
        assert_has_token(&tokens, "// 99", DiffSyntaxKind::Comment);
        assert!(
            !tokens
                .iter()
                .any(|token| { token.kind == DiffSyntaxKind::Number && token.text == "99" })
        );
    }

    #[test]
    fn rust_strings_do_not_lex_their_contents_as_code() {
        let line =
            "let text = r#\"fn \"quoted\" /* no */\"#; call(\"ok\", 42); // \"still comment\"";
        let tokens = tokenize(line, "src/lib.rs");
        assert_has_token(
            &tokens,
            "r#\"fn \"quoted\" /* no */\"#",
            DiffSyntaxKind::String,
        );
        assert_has_token(&tokens, "call", DiffSyntaxKind::Function);
        assert_has_token(&tokens, "\"ok\"", DiffSyntaxKind::String);
        assert_has_token(&tokens, "42", DiffSyntaxKind::Number);
        assert_has_token(&tokens, "// \"still comment\"", DiffSyntaxKind::Comment);
        assert!(
            !tokens.iter().any(|token| {
                token.kind == DiffSyntaxKind::Comment && token.text.contains("no")
            })
        );
    }

    #[test]
    fn rust_char_literals_and_lifetimes_are_distinct() {
        let tokens = tokenize("let a = 'x'; let b = 'static;", "src/lib.rs");
        assert_has_token(&tokens, "'x'", DiffSyntaxKind::String);
        assert!(!tokens.iter().any(|token| {
            token.kind == DiffSyntaxKind::String && token.text.starts_with("'static")
        }));
    }

    #[test]
    fn block_comments_close_and_rust_nested_comments_are_supported() {
        let rust = tokenize("/* outer /* inner */ done */ let n = 7;", "src/lib.rs");
        assert_has_token(
            &rust,
            "/* outer /* inner */ done */",
            DiffSyntaxKind::Comment,
        );
        assert_has_token(&rust, "let", DiffSyntaxKind::Keyword);
        assert_has_token(&rust, "7", DiffSyntaxKind::Number);

        let ts = tokenize("/* outer /* inner */ let n = 7;", "src/view.ts");
        assert_has_token(&ts, "/* outer /* inner */", DiffSyntaxKind::Comment);
        assert_has_token(&ts, "let", DiffSyntaxKind::Keyword);
        assert_has_token(&ts, "7", DiffSyntaxKind::Number);
    }

    #[test]
    fn unterminated_block_comments_and_strings_extend_to_end_of_line() {
        let comment = tokenize("let n = 1; /* open", "src/lib.rs");
        assert_has_token(&comment, "/* open", DiffSyntaxKind::Comment);
        assert_has_token(&comment, "1", DiffSyntaxKind::Number);

        let string = tokenize("const value = \"open", "src/view.ts");
        assert_has_token(&string, "\"open", DiffSyntaxKind::String);
    }

    #[test]
    fn classifies_typescript_keywords_types_calls_and_templates() {
        let tokens = tokenize(
            "export async function greet(name: string): Promise<void> { return `hi ${name}`; }",
            "src/view.tsx",
        );
        for keyword in ["export", "async", "function", "return"] {
            assert_has_token(&tokens, keyword, DiffSyntaxKind::Keyword);
        }
        assert_has_token(&tokens, "greet", DiffSyntaxKind::Function);
        assert_has_token(&tokens, "string", DiffSyntaxKind::Type);
        assert_has_token(&tokens, "Promise", DiffSyntaxKind::Type);
        assert_has_token(&tokens, "void", DiffSyntaxKind::Type);
        assert_has_token(&tokens, "`hi ${name}`", DiffSyntaxKind::String);
    }

    #[test]
    fn classifies_python_functions_types_and_comments() {
        let tokens = tokenize(
            "def total(items: list[int]) -> int:  # sum 0x10",
            "scripts/tool.py",
        );
        assert_has_token(&tokens, "def", DiffSyntaxKind::Keyword);
        assert_has_token(&tokens, "total", DiffSyntaxKind::Function);
        assert_has_token(&tokens, "list", DiffSyntaxKind::Type);
        assert_has_token(&tokens, "int", DiffSyntaxKind::Type);
        assert_has_token(&tokens, "# sum 0x10", DiffSyntaxKind::Comment);
        assert!(
            !tokens
                .iter()
                .any(|token| token.kind == DiffSyntaxKind::Number)
        );
    }

    #[test]
    fn python_triple_quotes_and_prefixed_strings_are_lossless() {
        let tokens = tokenize(
            "doc = \"\"\"// not a comment 42\"\"\" + call()",
            "scripts/tool.py",
        );
        assert_has_token(
            &tokens,
            "\"\"\"// not a comment 42\"\"\"",
            DiffSyntaxKind::String,
        );
        assert_has_token(&tokens, "call", DiffSyntaxKind::Function);

        let tokens = tokenize("value = f\"{count:02d}\"", "scripts/tool.py");
        assert_has_token(&tokens, "f\"{count:02d}\"", DiffSyntaxKind::String);
    }

    #[test]
    fn classifies_json_strings_numbers_and_literals() {
        let tokens = tokenize(
            "{\"enabled\": true, \"count\": 12.5e-2, \"nothing\": null}",
            "data.json",
        );
        assert_has_token(&tokens, "\"enabled\"", DiffSyntaxKind::String);
        assert_has_token(&tokens, "true", DiffSyntaxKind::Keyword);
        assert_has_token(&tokens, "12.5e-2", DiffSyntaxKind::Number);
        assert_has_token(&tokens, "null", DiffSyntaxKind::Keyword);

        let tokens = tokenize("{\"url\": \"https://example.test/a//b\"}", "data.json");
        assert_has_token(
            &tokens,
            "\"https://example.test/a//b\"",
            DiffSyntaxKind::String,
        );
        assert!(
            !tokens
                .iter()
                .any(|token| token.kind == DiffSyntaxKind::Comment)
        );
    }

    #[test]
    fn classifies_shell_functions_variables_numbers_and_comments() {
        let tokens = tokenize("run_task() { echo \"$HOME\" 0x10; } # 99", "scripts/run.sh");
        assert_has_token(&tokens, "run_task", DiffSyntaxKind::Function);
        assert_has_token(&tokens, "\"$HOME\"", DiffSyntaxKind::String);
        assert_has_token(&tokens, "0x10", DiffSyntaxKind::Number);
        assert_has_token(&tokens, "# 99", DiffSyntaxKind::Comment);

        let no_comment = tokenize("echo foo#bar", "scripts/run.sh");
        assert!(
            !no_comment
                .iter()
                .any(|token| token.kind == DiffSyntaxKind::Comment)
        );

        let comment = tokenize("echo foo # bar", "scripts/run.sh");
        assert_has_token(&comment, "# bar", DiffSyntaxKind::Comment);

        let variable = tokenize("echo ${HOME:-/tmp} $1 $?", "scripts/run.sh");
        assert_has_token(&variable, "${HOME:-/tmp}", DiffSyntaxKind::Type);
        assert_has_token(&variable, "$1", DiffSyntaxKind::Type);
        assert_has_token(&variable, "$?", DiffSyntaxKind::Type);
    }

    #[test]
    fn classifies_common_markdown_constructs() {
        assert_has_token(
            &tokenize("# Release Notes", "README.md"),
            "# Release Notes",
            DiffSyntaxKind::Keyword,
        );
        assert_has_token(
            &tokenize("```rust", "README.md"),
            "```rust",
            DiffSyntaxKind::Keyword,
        );

        let tokens = tokenize(
            "Use `code` and [docs](https://example.test) <!-- note -->",
            "README.md",
        );
        assert_has_token(&tokens, "`code`", DiffSyntaxKind::String);
        assert_has_token(&tokens, "[docs]", DiffSyntaxKind::Type);
        assert_has_token(&tokens, "(https://example.test)", DiffSyntaxKind::Function);
        assert_has_token(&tokens, "<!-- note -->", DiffSyntaxKind::Comment);
    }

    #[test]
    fn extension_inference_is_case_insensitive_and_language_specific() {
        assert_has_token(
            &tokenize("match value {", "SRC/LIB.RS"),
            "match",
            DiffSyntaxKind::Keyword,
        );
        assert!(
            !tokenize("match value {", "src/view.ts")
                .iter()
                .any(|token| token.kind == DiffSyntaxKind::Keyword)
        );
        assert_has_token(
            &tokenize("def run():", "tool.PY"),
            "def",
            DiffSyntaxKind::Keyword,
        );
        assert!(
            !tokenize("def run():", "tool.rs")
                .iter()
                .any(|token| token.kind == DiffSyntaxKind::Keyword)
        );
        assert_has_token(
            &tokenize("then", "run.BASH"),
            "then",
            DiffSyntaxKind::Keyword,
        );
        assert!(
            !tokenize("then", "run.rs")
                .iter()
                .any(|token| token.kind == DiffSyntaxKind::Keyword)
        );
        assert_has_token(
            &tokenize("null", "data.JSON"),
            "null",
            DiffSyntaxKind::Keyword,
        );
        assert!(
            !tokenize("null", "data.rs")
                .iter()
                .any(|token| token.kind == DiffSyntaxKind::Keyword)
        );
        assert!(
            !tokenize("match value {", "file.unknown")
                .iter()
                .any(|token| token.kind != DiffSyntaxKind::Plain)
        );
    }

    #[test]
    fn numeric_formats_are_single_tokens_and_ranges_stay_intact() {
        let tokens = tokenize(
            "0x2A 0o77 0b1010 1_000 12.5 1e-3 .5 42u8 1..=2",
            "src/lib.rs",
        );
        for number in [
            "0x2A", "0o77", "0b1010", "1_000", "12.5", "1e-3", ".5", "42u8", "1", "2",
        ] {
            assert_has_token(&tokens, number, DiffSyntaxKind::Number);
        }
        assert_preserved(
            "0x2A 0o77 0b1010 1_000 12.5 1e-3 .5 42u8 1..=2",
            "src/lib.rs",
        );
    }

    #[test]
    fn keywords_are_not_mistaken_for_function_calls() {
        let tokens = tokenize("if (ready) { Vec::new(); assert!(ok); }", "src/lib.rs");
        assert_has_token(&tokens, "if", DiffSyntaxKind::Keyword);
        assert!(
            !tokens
                .iter()
                .any(|token| { token.text == "if" && token.kind == DiffSyntaxKind::Function })
        );
        assert_has_token(&tokens, "Vec", DiffSyntaxKind::Type);
        assert_has_token(&tokens, "new", DiffSyntaxKind::Function);
        assert_has_token(&tokens, "assert", DiffSyntaxKind::Function);
    }

    #[test]
    fn tokenization_is_deterministic_and_tokens_are_nonempty() {
        let line = "let café = \"🦀\"; call(值); /* λ */";
        let first = tokenize(line, "src/lib.rs");
        let second = tokenize(line, "src/lib.rs");
        assert_eq!(first, second);
        assert!(first.iter().all(|token| !token.text.is_empty()));
        assert_preserved(line, "src/lib.rs");
    }

    #[test]
    fn syntax_colors_are_distinct_and_high_contrast() {
        let kinds = [
            DiffSyntaxKind::Plain,
            DiffSyntaxKind::Keyword,
            DiffSyntaxKind::String,
            DiffSyntaxKind::Number,
            DiffSyntaxKind::Comment,
            DiffSyntaxKind::Type,
            DiffSyntaxKind::Function,
        ];
        let colors: Vec<u32> = kinds.iter().copied().map(syntax_color).collect();
        for (index, color) in colors.iter().enumerate() {
            assert!(
                !colors[..index].contains(color),
                "duplicate color {color:#x}"
            );
            assert!(
                contrast_ratio(*color, crate::hive_theme::BG_EDITOR) >= 4.5,
                "{:?} color {color:#x} lacks AA contrast",
                kinds[index]
            );
        }
    }

    fn contrast_ratio(foreground: u32, background: u32) -> f64 {
        let foreground = relative_luminance(foreground);
        let background = relative_luminance(background);
        let lighter = foreground.max(background);
        let darker = foreground.min(background);
        (lighter + 0.05) / (darker + 0.05)
    }

    fn relative_luminance(rgb: u32) -> f64 {
        fn linear(channel: u8) -> f64 {
            let channel = channel as f64 / 255.0;
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        }

        0.2126 * linear(((rgb >> 16) & 0xff) as u8)
            + 0.7152 * linear(((rgb >> 8) & 0xff) as u8)
            + 0.0722 * linear((rgb & 0xff) as u8)
    }
}
