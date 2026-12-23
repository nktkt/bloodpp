//! Value classes become Blood structs and companion functions. No runtime
//! object model, allocation, dynamic dispatch, or hidden cloning is required.

use crate::{Generated, Result, Token, Tokens};
use std::{collections::HashSet, ops::Range};

pub(super) fn lower(src: &Generated, items: &[Token]) -> Result<Generated> {
    let t = Tokens { src, items };
    let mut out = Generated::default();
    let mut cursor = 0;
    let mut i = 0;
    while i < t.len() {
        match t.at(i) {
            "class" | "extend" if t.word(i + 1) => {
                out.copy(src, cursor..t.start(i));
                let end = class(t, i, &mut out)?;
                cursor = items[end - 1].end;
                i = end;
            }
            "fn" if t.word(i + 1) => {
                if let Some(f) = function(t, i)? {
                    if f.arrow {
                        out.copy(src, cursor..t.start(f.body));
                        emit_body(t, &f, &mut out);
                        cursor = items[f.end - 1].end;
                    }
                    i = f.end;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out.copy(src, cursor..src.text.len());
    Ok(out)
}

pub(crate) fn function_end(t: Tokens<'_>, start: usize) -> Result<Option<usize>> {
    Ok(function(t, start)?.map(|f| f.end))
}

pub(crate) struct Function {
    pub(crate) args: usize,
    pub(crate) body: usize,
    pub(crate) end: usize,
    pub(crate) arrow: bool,
}

pub(crate) fn function(t: Tokens<'_>, start: usize) -> Result<Option<Function>> {
    let mut i = start + 2;
    while t.at(i) == "." && t.word(i + 1) {
        i += 2;
    }
    let args = t.angles(i)?;
    if !t.group(args, b'(') {
        return Ok(None);
    }
    i = args + 1;
    while i < t.len() {
        if t.group(i, b'{') {
            if matches!(t.at(i - 1), "needs" | "fails" | "ensures" | "from") {
                i += 1;
                continue;
            }
            return Ok(Some(Function {
                args,
                body: i,
                end: i + 1,
                arrow: false,
            }));
        }
        if t.at(i) == "=>" {
            let body = i;
            i += 1;
            while i < t.len() && t.at(i) != ";" {
                if i > body + 1
                    && t.newline(i)
                    && !matches!(t.at(i), "|>" | "." | "else" | "catch")
                    && !matches!(
                        t.at(i - 1),
                        "|>" | "+" | "-" | "*" | "/" | "&&" | "||" | "??"
                    )
                {
                    break;
                }
                i += 1;
            }
            if i == body + 1 {
                return Err(t.error("BPP102", body, "expected an expression after '=>'"));
            }
            if t.at(i) == ";" {
                i += 1;
            }
            return Ok(Some(Function {
                args,
                body,
                end: i,
                arrow: true,
            }));
        }
        if matches!(
            t.at(i),
            ";" | "fn" | "test" | "class" | "extend" | "namespace" | "pub" | "priv"
        ) {
            break;
        }
        i += 1;
    }
    Ok(None)
}

fn emit_body(t: Tokens<'_>, f: &Function, out: &mut Generated) {
    let body = &t.items[f.body];
    if f.arrow {
        out.insert(t.src, body.start, "{ ");
        let last = f.end - 1 - usize::from(t.at(f.end - 1) == ";");
        out.copy(t.src, t.start(f.body + 1)..t.items[last].end);
        out.insert(t.src, body.start, " }");
    } else {
        out.copy(t.src, body.span());
    }
}

struct Type<'a> {
    name: &'a str,
    anchor: usize,
    params: Option<Range<usize>>,
    applied: String,
    visibility: &'a str,
}

impl Type<'_> {
    fn parameters(&self, out: &mut Generated, src: &Generated, extra: Option<Range<usize>>) {
        if self.params.is_none() && extra.is_none() {
            return;
        }
        out.insert(src, self.anchor, "<");
        if let Some(params) = &self.params {
            out.copy(src, params.clone());
            if extra.is_some() {
                out.insert(src, self.anchor, ", ");
            }
        }
        if let Some(span) = extra {
            out.copy(src, span);
        }
        out.insert(src, self.anchor, ">");
    }
}

fn type_header<'a>(t: Tokens<'a>, start: usize) -> Result<(Type<'a>, usize)> {
    let name = t.at(start + 1);
    let anchor = t.start(start + 1);
    let begin = start + 2;
    let end = t.angles(begin)?;
    let mut applied = name.to_owned();
    let mut params = None;
    if begin != end {
        let mut names = Vec::new();
        let mut j = begin + 1;
        while j < end - 1 {
            if !t.word(j) {
                return Err(t.error("BPP103", j, "expected a type parameter name"));
            }
            if names.contains(&t.at(j)) {
                return Err(t.error("BPP103", j, "duplicate type parameter"));
            }
            names.push(t.at(j));
            j += 1;
            while j < end - 1 && t.at(j) != "," {
                j = if t.at(j) == "<" { t.angles(j)? } else { j + 1 };
            }
            if t.at(j) == "," {
                j += 1;
            }
        }
        if names.is_empty() {
            return Err(t.error("BPP103", begin, "empty type parameter list"));
        }
        applied += &format!("<{}>", names.join(", "));
        let last = end - 2 - usize::from(t.at(end - 2) == ",");
        params = Some(t.start(begin + 1)..t.items[last].end);
    }
    let visibility = match start.checked_sub(1).map(|i| t.at(i)) {
        Some("pub") => "pub ",
        Some("priv") => "priv ",
        _ => "",
    };
    Ok((
        Type {
            name,
            anchor,
            params,
            applied,
            visibility,
        },
        end,
    ))
}

struct Field<'a> {
    name: &'a Token,
    definition: Range<usize>,
    parameter: Range<usize>,
}

fn fields<'a>(t: Tokens<'a>, in_body: bool) -> Result<(Vec<Field<'a>>, usize)> {
    let mut list = Vec::new();
    let mut names = HashSet::new();
    let mut i = 0;
    while i < t.len() {
        let start = i;
        if matches!(t.at(i), "pub" | "priv") {
            i += 1;
        }
        if in_body && matches!(t.at(i), "@" | "fn" | "mut" | "move" | "static") {
            return Ok((list, start));
        }
        if !t.word(i) || t.at(i + 1) != ":" {
            return Err(t.error(
                "BPP104",
                i,
                "expected a field 'name: Type' before the methods",
            ));
        }
        let name = &t.items[i];
        if !names.insert(t.at(i)) {
            return Err(t.error("BPP105", i, "duplicate field"));
        }
        i += 2;
        let ty = i;
        let mut default = false;
        while i < t.len() && !matches!(t.at(i), "," | ";") {
            if i > ty
                && t.newline(i)
                && (t.at(i + 1) == ":"
                    || matches!(
                        t.at(i),
                        "pub" | "priv" | "fn" | "mut" | "static" | "move" | "@"
                    ))
            {
                break;
            }
            if t.at(i) == "=" {
                default = true;
            }
            if t.at(i) == "<" && !default {
                i = t.angles(i)?;
            } else {
                i += 1;
            }
        }
        if ty == i || t.at(ty) == "=" || t.at(i - 1) == "=" {
            return Err(t.error("BPP106", ty, "missing field type or default value"));
        }
        let end = t.items[i - 1].end;
        list.push(Field {
            name,
            definition: t.start(start)..end,
            parameter: name.start..end,
        });
        if matches!(t.at(i), "," | ";") {
            i += 1;
        }
    }
    Ok((list, i))
}

fn constructor(src: &Generated, ty: &Type<'_>, fields: &[Field<'_>], out: &mut Generated) {
    let at = ty.anchor;
    out.insert(src, at, &format!("\n{}fn {}.new", ty.visibility, ty.name));
    ty.parameters(out, src, None);
    out.insert(src, at, "(");
    for (i, field) in fields.iter().enumerate() {
        if i != 0 {
            out.insert(src, at, ", ");
        }
        out.insert(src, field.name.start, "move ");
        out.copy(src, field.parameter.clone());
    }
    out.insert(src, at, &format!(") -> {} {{ {} {{ ", ty.applied, ty.name));
    for (i, field) in fields.iter().enumerate() {
        if i != 0 {
            out.insert(src, at, ", ");
        }
        out.copy(src, field.name.span());
        out.insert(src, field.name.start, ": move ");
        out.copy(src, field.name.span());
    }
    out.insert(src, at, " } }");
}

fn class(t: Tokens<'_>, start: usize, out: &mut Generated) -> Result<usize> {
    let extension = t.at(start) == "extend";
    let (ty, mut i) = type_header(t, start)?;
    if extension && !ty.visibility.is_empty() {
        return Err(t.error("BPP107", start, "put visibility on each extension method"));
    }
    let header_end = t.items[i - 1].end;
    let primary = t.group(i, b'(') && !extension;
    let mut members = Vec::new();
    if primary {
        members = fields(t.nested(&t.items[i]), false)?.0;
        i += 1;
    }
    let body = if t.group(i, b'{') {
        let nested = t.nested(&t.items[i]);
        i += 1;
        Some(nested)
    } else if primary && t.at(i) == ";" {
        i += 1;
        None
    } else {
        return Err(t.error("BPP108", i, "expected a class or extension body in braces"));
    };
    let mut first_method = 0;
    if !extension {
        if !primary && let Some(body) = body {
            (members, first_method) = fields(body, true)?;
        }
        out.insert(t.src, t.start(start), "struct ");
        out.copy(t.src, ty.anchor..header_end);
        out.insert(t.src, ty.anchor, " { ");
        for (index, field) in members.iter().enumerate() {
            if index != 0 {
                out.insert(t.src, ty.anchor, ", ");
            }
            out.copy(t.src, field.definition.clone());
        }
        out.insert(t.src, ty.anchor, " }");
    }
    let mut methods = Generated::default();
    let mut has_new = false;
    if let Some(body) = body {
        has_new = emit_methods(body, first_method, &ty, &mut methods)?;
    }
    if !extension && !has_new {
        constructor(t.src, &ty, &members, out);
    }
    out.copy(&methods, 0..methods.text.len());
    Ok(i)
}

fn emit_methods(t: Tokens<'_>, mut i: usize, ty: &Type<'_>, out: &mut Generated) -> Result<bool> {
    let mut names = HashSet::new();
    while i < t.len() {
        if t.at(i) == ";" {
            i += 1;
            continue;
        }
        let start = i;
        while t.at(i) == "@" && t.word(i + 1) {
            i += 2;
            while t.at(i) == "." && t.word(i + 1) {
                i += 2;
            }
            if t.group(i, b'(') {
                i += 1;
            }
        }
        if matches!(t.at(i), "pub" | "priv") {
            i += 1;
        }
        let mode = t.at(i);
        let qualifier = i;
        if matches!(mode, "static" | "mut" | "move") {
            i += 1;
        }
        if t.at(i) != "fn" || !t.word(i + 1) {
            return Err(t.error(
                "BPP109",
                i,
                "expected a method, e.g. 'pub mut fn reset() { ... }'",
            ));
        }
        let Some(f) = function(t, i)? else {
            return Err(t.error("BPP110", i, "a method needs a parameter list and a body"));
        };
        let name = t.at(i + 1);
        if !names.insert(name) {
            return Err(t.error("BPP111", i + 1, "duplicate method name"));
        }
        if name == "new" && mode != "static" {
            return Err(t.error(
                "BPP112",
                i + 1,
                "a custom constructor must be 'static fn new'",
            ));
        }
        if t.at(i + 2) == "." {
            return Err(t.error("BPP113", i + 1, "use an unqualified method name"));
        }
        let args = &t.items[f.args];
        if mode != "static"
            && args
                .children()
                .windows(2)
                .any(|pair| pair[0].text(t.src) == "this" && pair[1].text(t.src) == ":")
        {
            return Err(t.error("BPP114", f.args, "'this' is the implicit receiver"));
        }
        out.insert(t.src, t.start(i), "\n");
        out.copy(t.src, t.start(start)..t.start(qualifier));
        out.insert(t.src, t.start(i), &format!("fn {}.", ty.name));
        out.copy(t.src, t.items[i + 1].span());
        let params = if f.args > i + 2 {
            Some(t.items[i + 2].end..t.start(f.args - 1))
        } else {
            None
        };
        ty.parameters(out, t.src, params);
        out.insert(t.src, args.start, "(");
        if mode != "static" {
            let prefix = match mode {
                "move" => "move ",
                "mut" => "mut ",
                _ => "",
            };
            out.insert(
                t.src,
                t.start(qualifier),
                &format!("{prefix}this: {}", ty.applied),
            );
            if !args.children().is_empty() {
                out.insert(t.src, args.start, ", ");
            }
        }
        // Self is local to the method signature and its body. Do not touch
        // string contents, comments or identifiers such as Selfish.
        let mut raw = Generated::default();
        raw.copy(t.src, args.start..t.start(f.body));
        emit_body(t, &f, &mut raw);
        if raw.text.contains("Self") {
            let tokens = crate::scan(&mut raw)?;
            expand_self(
                Tokens {
                    src: &raw,
                    items: &tokens,
                },
                1..raw.text.len(),
                ty,
                out,
            );
        } else {
            out.copy(&raw, 1..raw.text.len());
        }
        i = f.end;
    }
    Ok(names.contains("new"))
}

fn expand_self(t: Tokens<'_>, span: Range<usize>, ty: &Type<'_>, out: &mut Generated) {
    let mut pos = span.start;
    for (i, token) in t.items.iter().enumerate() {
        if !token.children().is_empty() {
            let start = pos.max(token.start);
            out.copy(t.src, pos..start);
            expand_self(t.nested(token), start..token.end, ty, out);
            pos = token.end;
        } else if t.at(i) == "Self" {
            out.copy(t.src, pos..token.start);
            let name = if matches!(t.at(i + 1), "." | "::") {
                ty.name
            } else {
                &ty.applied
            };
            out.insert(t.src, token.start, name);
            pos = token.end;
        }
    }
    out.copy(t.src, pos..span.end);
}
