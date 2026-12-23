//! Lexical decisions shared with the interactive driver.
use crate::{Generated, Result, Token, Tokens, lex::Kind, scan};

/// What an interactive input contributes to a Blood++ program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fragment {
    Empty,
    More,
    Declaration,
    Statement,
    Expression,
}

/// Classify one interactive entry. Ignore delimiters in comments and strings.
pub fn fragment(text: &str) -> Result<Fragment> {
    let mut src = Generated::identity(text.to_owned());
    let tokens = match scan(&mut src) {
        Err(e) if matches!(e.code, "BPP003" | "BPP004" | "BPP005" | "BPP006") => {
            return Ok(Fragment::More);
        }
        other => other?,
    };
    let t = Tokens {
        src: &src,
        items: &tokens,
    };
    if tokens.is_empty() {
        return Ok(Fragment::Empty);
    }
    if matches!(
        t.at(t.len() - 1),
        "=>" | "=" | ":=" | "|>" | "->" | "," | "+" | "-" | "*" | "/" | "&&" | "||" | "??"
    ) {
        return Ok(Fragment::More);
    }
    let mut head = 0;
    while t.at(head) == "@" {
        head += 2;
        if t.group(head, b'(') {
            head += 1;
        }
    }
    while matches!(
        t.at(head),
        "pub" | "priv" | "extern" | "static" | "unsafe" | "shareable"
    ) {
        head += 1;
    }
    if head >= t.len() {
        return Ok(Fragment::More);
    }
    if matches!(
        t.at(head),
        "fn" | "class"
            | "struct"
            | "enum"
            | "trait"
            | "extend"
            | "impl"
            | "type"
            | "const"
            | "test"
            | "service"
            | "layer"
            | "use"
            | "import"
            | "namespace"
    ) {
        return Ok(Fragment::Declaration);
    }
    if matches!(
        t.at(0),
        "let"
            | "repeat"
            | "guard"
            | "for"
            | "while"
            | "assert"
            | "return"
            | "break"
            | "continue"
            | "fail"
            | "defer"
    ) || tokens.iter().any(|x| {
        matches!(
            x.text(&src),
            ";" | ":=" | "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "^=" | "&=" | "|=" | "++" | "--"
        )
    }) {
        return Ok(Fragment::Statement);
    }
    Ok(Fragment::Expression)
}

/// Give standalone numbers a slot only after Blood reports an untyped literal.
/// Do not touch strings, comments, tuple selectors or existing suffixes.
pub fn default_numbers(text: &str) -> Result<String> {
    fn visit(src: &Generated, items: &[Token], edits: &mut Vec<(usize, &'static str)>) {
        let t = Tokens { src, items };
        let mut start = 0;
        // Infer a common fallback for the operands in each expression, but
        // never propagate a suffix across an argument or statement boundary.
        for end in (0..items.len())
            .filter(|&i| {
                matches!(
                    t.at(i),
                    "," | ";" | ":=" | "=" | "=>" | "&&" | "||" | "==" | "!="
                )
            })
            .chain(std::iter::once(items.len()))
        {
            let mut numbers = vec![];
            let mut signed = false;
            let mut float = false;
            for (i, token) in items.iter().enumerate().take(end).skip(start) {
                if matches!(token.kind, Kind::Group(..)) {
                    visit(src, token.children(), edits);
                }
                let word = t.at(i);
                signed |= word == "-";
                if !word.starts_with(|c: char| c.is_ascii_digit())
                    || !word.bytes().all(|b| b.is_ascii_digit() || b == b'_')
                    || (i > 0 && t.at(i - 1) == ".")
                {
                    continue;
                }
                if t.at(i + 1) == "."
                    && t.before(i + 1).is_empty()
                    && t.before(i + 2).is_empty()
                    && t.at(i + 2).starts_with(|c: char| c.is_ascii_digit())
                {
                    if t.at(i + 2).bytes().all(|b| b.is_ascii_digit() || b == b'_') {
                        float = true;
                        numbers.push(items[i + 2].end);
                    }
                } else {
                    numbers.push(token.end);
                }
            }
            let suffix = if float {
                "f64"
            } else if signed {
                "i64"
            } else {
                "u64"
            };
            edits.extend(numbers.into_iter().map(|pos| (pos, suffix)));
            start = end + 1;
        }
    }
    let mut src = Generated::identity(text.to_owned());
    let tokens = scan(&mut src)?;
    let mut edits = vec![];
    visit(&src, &tokens, &mut edits);
    edits.sort_unstable();
    let mut result = text.to_owned();
    for (at, suffix) in edits.into_iter().rev() {
        result.insert_str(at, suffix);
    }
    Ok(result)
}
