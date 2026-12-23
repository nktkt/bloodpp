//! The editor outline reuses the same delimiter and literal handling as the
//! compiler. Positions are byte offsets in the original document.

use crate::{Generated, Result, Token, Tokens, scan};
use std::ops::Range;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum SymbolKind {
    Class,
    Extension,
    Struct,
    Enum,
    Trait,
    Function,
    Method,
    Test,
}

#[derive(Debug)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub span: Range<usize>,
    pub name_span: Range<usize>,
    pub children: Vec<Symbol>,
}

/// Find declarations in the document without running the Blood compiler.
pub fn outline(text: &str) -> Result<Vec<Symbol>> {
    let mut src = Generated::identity(text.to_owned());
    let tokens = scan(&mut src)?;
    Ok(items(
        Tokens {
            src: &src,
            items: &tokens,
        },
        false,
    ))
}

fn items(t: Tokens<'_>, methods: bool) -> Vec<Symbol> {
    let mut result = Vec::new();
    let mut i = 0;
    while i + 1 < t.len() {
        let kind = match t.at(i) {
            "class" => SymbolKind::Class,
            "extend" => SymbolKind::Extension,
            "struct" => SymbolKind::Struct,
            "enum" => SymbolKind::Enum,
            "trait" => SymbolKind::Trait,
            "fn" if methods => SymbolKind::Method,
            "fn" => SymbolKind::Function,
            "test" => SymbolKind::Test,
            _ => {
                i += 1;
                continue;
            }
        };
        let name = &t.items[i + 1];
        if !name.is_word() && kind != SymbolKind::Test {
            i += 1;
            continue;
        }
        let mut end_name = i + 2;
        while t.at(end_name) == "." && t.word(end_name + 1) {
            end_name += 2;
        }
        let name_span = name.start..t.items[end_name - 1].end;
        let mut end = end_name;
        let mut children = Vec::new();
        if matches!(kind, SymbolKind::Function | SymbolKind::Method) {
            if let Ok(Some(last)) = crate::declarations::function_end(t, i) {
                end = last;
            }
        } else {
            while end < t.len() {
                let tok = &t.items[end];
                if tok.group(b'{').is_some() {
                    if matches!(kind, SymbolKind::Class | SymbolKind::Extension) {
                        children = items(t.nested(tok), true);
                    }
                    end += 1;
                    break;
                }
                if t.at(end) == ";" {
                    end += 1;
                    break;
                }
                if matches!(
                    t.at(end),
                    "pub" | "priv" | "fn" | "class" | "extend" | "test"
                ) {
                    break;
                }
                end += 1;
            }
        }
        result.push(symbol(
            t.src,
            &t.items[i],
            &t.items[end - 1],
            name_span,
            kind,
            children,
        ));
        i = end;
    }
    result
}

fn symbol(
    src: &Generated,
    start: &Token,
    end: &Token,
    name_span: Range<usize>,
    kind: SymbolKind,
    children: Vec<Symbol>,
) -> Symbol {
    Symbol {
        name: src.text[name_span.clone()].trim_matches('"').to_owned(),
        kind,
        span: start.start..end.end,
        name_span,
        children,
    }
}
