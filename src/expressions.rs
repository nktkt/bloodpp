//! Statement extensions and pipelines. Delimiters are a tree, so separators
//! inside calls, matches, closures and string literals cannot split a stage.

use crate::{Generated, Result, Token, Tokens};
use std::ops::Range;

pub(super) fn lower(src: &Generated, items: &[Token]) -> Result<Generated> {
    let mut out = Generated::default();
    statements(Tokens { src, items }, 0..src.text.len(), &mut out)?;
    Ok(out)
}

fn statements(t: Tokens<'_>, range: Range<usize>, out: &mut Generated) -> Result<()> {
    let mut pos = range.start;
    let mut i = 0;
    while i < t.len() {
        let token = &t.items[i];
        let at = token.start;
        let prev = if i > 0 { t.at(i - 1) } else { "" };
        let next = t.at(i + 1);
        // The extension words are contextual. In particular the standard
        // library uses guard as an argument, a field and an indexable buffer.
        let operand = !t.newline(i + 1)
            && ((t.word(i + 1) && next != "is")
                || next == "!"
                || t.group(i + 1, b'(')
                || next.starts_with(|ch: char| ch.is_ascii_digit() || matches!(ch, '"' | '\'')));
        // A call to a normal Blood function named guard or repeat remains a call.
        let call =
            t.group(i + 1, b'(') && !matches!(t.at(i + 2), "else" | "as") && !t.group(i + 2, b'{');
        let is_start = i == 0 || t.newline(i) || matches!(prev, ";" | "=>") || t.group(i - 1, b'{');
        out.copy(t.src, pos..at);
        match t.at(i) {
            "guard" if is_start && !call && operand => {
                let Some(else_at) = (i + 1..t.len())
                    .take_while(|&j| t.at(j) != ";")
                    .find(|&j| t.at(j) == "else" && t.group(j + 1, b'{'))
                else {
                    return Err(t.error("BPP201", i, "expected 'guard condition else { ... }'"));
                };
                if else_at == i + 1 {
                    return Err(t.error("BPP201", i, "guard needs a condition"));
                }
                if next == "let" {
                    // Blood already supports refutable let with an else block.
                    pos = t.start(i + 1);
                    i += 1;
                    continue;
                }
                out.insert(t.src, at, "if !(");
                statements(
                    Tokens {
                        src: t.src,
                        items: &t.items[i + 1..else_at],
                    },
                    t.start(i + 1)..t.items[else_at - 1].end,
                    out,
                )?;
                out.insert(t.src, t.start(else_at), ")");
                pos = t.items[else_at].end;
                i = else_at + 1;
                continue;
            }
            "repeat" if is_start && !call && (operand || t.group(i + 1, b'{')) => {
                let Some(body) = (i + 1..t.len())
                    .take_while(|&j| t.at(j) != ";")
                    .find(|&j| t.group(j, b'{'))
                else {
                    return Err(t.error("BPP202", i, "expected 'repeat count [as index] { ... }'"));
                };
                let named = body >= i + 3 && t.at(body - 2) == "as";
                let end = body - if named { 2 } else { 0 };
                if end <= i + 1 || t.at(end - 1) == "as" || (named && !t.word(body - 1)) {
                    return Err(t.error("BPP202", i, "expected 'repeat count [as index] { ... }'"));
                }
                out.insert(t.src, at, "for ");
                if named {
                    out.copy(t.src, t.items[body - 1].span());
                } else {
                    out.insert(t.src, at, "_");
                }
                out.insert(t.src, at, " in 0u64..(");
                statements(
                    Tokens {
                        src: t.src,
                        items: &t.items[i + 1..end],
                    },
                    t.start(i + 1)..t.items[end - 1].end,
                    out,
                )?;
                out.insert(t.src, at, ") ");
                pos = t.start(body);
                i = body;
                continue;
            }
            "new"
                if t.word(i + 1)
                    && !matches!(next, "is" | "in" | "else")
                    && !matches!(prev, "." | "::" | "fn" | "let" | "for")
                    && !t.newline(i + 1) =>
            {
                let mut end = i + 2;
                while matches!(t.at(end), "." | "::") && t.word(end + 1) {
                    end += 2;
                }
                let args = t.angles(end)?;
                if !t.group(args, b'(') {
                    return Err(t.error("BPP205", i, "expected 'new Type(arguments)'"));
                }
                for part in &t.items[i + 1..end] {
                    if part.text(t.src) == "::" {
                        out.insert(t.src, part.start, ".");
                    } else {
                        out.copy(t.src, part.span());
                    }
                }
                out.insert(t.src, at, ".new");
                pos = t.items[end - 1].end;
                i = end;
                continue;
            }
            "::" if t.word(i + 1) => out.insert(t.src, at, "."),
            "++" | "--" if i > 0 && (next.is_empty() || next == ";" || t.newline(i + 1)) => {
                out.insert(t.src, at, if t.at(i) == "++" { " += 1" } else { " -= 1" });
            }
            ":=" => {
                return Err(t.error(
                    "BPP203",
                    i,
                    "a short binding needs a single name before ':='",
                ));
            }
            _ if next == ":=" && token.is_word() && is_start => {
                if i + 2 == t.len() || t.at(i + 2) == ";" {
                    return Err(t.error("BPP204", i + 1, "missing binding value"));
                }
                out.insert(t.src, at, "let ");
                out.copy(t.src, token.span());
                out.insert(t.src, t.start(i + 1), " = ");
                i += 2;
                pos = t.start(i);
                continue;
            }
            _ if !token.children().is_empty() => statements(t.nested(token), token.span(), out)?,
            _ => out.copy(t.src, token.span()),
        }
        pos = token.end;
        i += 1;
    }
    out.copy(t.src, pos..range.end);
    Ok(())
}

pub(super) fn pipelines(src: &Generated, items: &[Token]) -> Result<Generated> {
    let mut out = Generated::default();
    pipe(Tokens { src, items }, 0..src.text.len(), &mut out)?;
    Ok(out)
}

fn nested(t: Tokens<'_>, range: Range<usize>, out: &mut Generated) -> Result<()> {
    let mut pos = range.start;
    for token in t.items {
        if token.children().is_empty() {
            continue;
        }
        out.copy(t.src, pos..token.start);
        pipe(t.nested(token), token.span(), out)?;
        pos = token.end;
    }
    out.copy(t.src, pos..range.end);
    Ok(())
}

fn boundary(s: &str) -> bool {
    matches!(
        s,
        "," | ";"
            | "="
            | "=>"
            | ":"
            | "+="
            | "-="
            | "*="
            | "/="
            | "%="
            | "|="
            | "&="
            | "^="
            | "=="
            | "!="
            | "<="
            | ">="
            | "&&"
            | "||"
            | "??"
            | "is"
            | "return"
            | "break"
            | "fail"
            | "if"
            | "match"
            | "for"
            | "while"
            | "in"
            | "let"
            | "assert"
            | "else"
    )
}

fn head_start(t: Tokens<'_>, min: usize, pipe: usize) -> Result<usize> {
    let mut i = pipe;
    while i > min && !boundary(t.at(i - 1)) {
        if i != pipe
            && t.newline(i)
            && !matches!(t.at(i), "." | "+" | "-" | "*" | "/" | "&&" | "||" | "??")
            && !matches!(t.at(i - 1), "+" | "-" | "*" | "/" | "&&" | "||" | "??")
        {
            break;
        }
        if t.at(i - 1) == ">" && t.group(i, b'(') {
            // Skip type arguments, including commas, in a generic call.
            let mut n = 1;
            let mut j = i - 1;
            while j > min && n > 0 {
                j -= 1;
                match t.at(j) {
                    ">" => n += 1,
                    "<" => n -= 1,
                    _ => {}
                }
            }
            if n == 0 {
                i = j;
                continue;
            }
        }
        if matches!(t.at(i - 1), ">" | "<") {
            // Two adjacent angles form a shift, not a comparison.
            if i > min + 1 && t.at(i - 1) == t.at(i - 2) && t.before(i - 1).is_empty() {
                i -= 2;
                continue;
            }
            break;
        }
        i -= 1;
    }
    if i == pipe {
        return Err(t.error("BPP301", pipe, "expected a value before '|>'"));
    }
    Ok(i)
}

struct Stage {
    prefix: Generated,
    suffix: Generated,
    end: usize,
}

// A hole is an entire argument, optionally introduced by move or mut. It
// cannot occur twice, so a side-effecting input is never duplicated.
fn hole(args: Tokens<'_>) -> Result<Option<usize>> {
    let mut found = None;
    let mut i = 0;
    let mut begin = 0;
    while i <= args.len() {
        if i == args.len() || args.at(i) == "," {
            if (i == begin + 1 || (i == begin + 2 && matches!(args.at(begin), "mut" | "move")))
                && args.at(i - 1) == "_"
            {
                if found.is_some() {
                    return Err(args.error(
                        "BPP302",
                        i - 1,
                        "only one '_' argument is allowed in a pipeline stage",
                    ));
                }
                found = Some(i - 1);
            }
            begin = i + 1;
        } else if args.at(i) == "<"
            && let Ok(end) = args.angles(i)
        {
            i = end;
            continue;
        }
        i += 1;
    }
    Ok(found)
}

fn stage(t: Tokens<'_>, op: usize) -> Result<Stage> {
    let mut prefix = Generated::default();
    let mut suffix = Generated::default();
    let mut i = op + 1;
    let at = t.start(op);
    let method = t.at(i) == ".";
    if method {
        i += 1;
    }
    if !t.word(i) || t.at(i) == "_" {
        return Err(t.error("BPP303", op, "expected a function or '.method' after '|>'"));
    }
    i += 1;
    while t.at(i) == "." && t.word(i + 1) {
        i += 2;
    }
    if t.at(i) == "<" && t.before(i).is_empty() {
        i = t.angles(i)?;
    }
    let path = t.start(op + 1)..t.items[i - 1].end;
    let call = t.group(i, b'(');
    if method {
        prefix.insert(t.src, at, "(");
        suffix.insert(t.src, at, ")");
        suffix.copy(t.src, path);
        if call {
            let args = &t.items[i];
            if hole(t.nested(args))?.is_some() {
                return Err(t.error(
                    "BPP304",
                    i,
                    "a method pipeline already uses the value as its receiver",
                ));
            }
            pipe(t.nested(args), args.span(), &mut suffix)?;
        } else {
            suffix.insert(t.src, at, "()");
        }
    } else {
        prefix.copy(t.src, path);
        prefix.insert(t.src, at, "(");
        if call {
            let token = &t.items[i];
            let args = t.nested(token);
            if let Some(index) = hole(args)? {
                pipe(
                    Tokens {
                        src: t.src,
                        items: &args.items[..index],
                    },
                    token.start + 1..args.start(index),
                    &mut prefix,
                )?;
                pipe(
                    Tokens {
                        src: t.src,
                        items: &args.items[index + 1..],
                    },
                    args.items[index].end..token.end - 1,
                    &mut suffix,
                )?;
            } else if args.len() != 0 {
                suffix.insert(t.src, at, ", ");
                pipe(args, token.start + 1..token.end - 1, &mut suffix)?;
            }
        }
        suffix.insert(t.src, at, ")");
    }
    if call {
        i += 1;
    }
    if t.at(i) == "?" {
        suffix.copy(t.src, t.items[i].span());
        i += 1;
    }
    Ok(Stage {
        prefix,
        suffix,
        end: i,
    })
}

fn pipe(t: Tokens<'_>, range: Range<usize>, out: &mut Generated) -> Result<()> {
    let mut pos = range.start;
    let mut from = 0;
    while let Some(op) = (from..t.len()).find(|&j| t.at(j) == "|>") {
        let start = head_start(t, from, op)?;
        if from != 0 && start == from && !t.newline(from) {
            return Err(t.error(
                "BPP305",
                op,
                "parenthesize a pipeline used inside another arithmetic expression",
            ));
        }
        nested(
            Tokens {
                src: t.src,
                items: &t.items[from..start],
            },
            pos..t.start(start),
            out,
        )?;
        let mut stages = Vec::new();
        let mut i = op;
        while t.at(i) == "|>" {
            let s = stage(t, i)?;
            i = s.end;
            stages.push(s);
        }
        // Emit a whole chain in linear time, with one copy of its input.
        for s in stages.iter().rev() {
            out.copy(&s.prefix, 0..s.prefix.text.len());
        }
        nested(
            Tokens {
                src: t.src,
                items: &t.items[start..op],
            },
            t.start(start)..t.items[op - 1].end,
            out,
        )?;
        for s in &stages {
            out.copy(&s.suffix, 0..s.suffix.text.len());
        }
        pos = t.items[i - 1].end;
        from = i;
    }
    nested(
        Tokens {
            src: t.src,
            items: &t.items[from..],
        },
        pos..range.end,
        out,
    )
}
