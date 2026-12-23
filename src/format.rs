//! Whitespace-only formatter. Delimiters come from the same lexer as the
//! compiler; quotes and the contents of block comments are copied verbatim.
use crate::{Diagnostic, Generated, Result, Token, Tokens, compile, lex::Kind, scan};

/// Format a Blood++ source file using four spaces per indentation level.
/// Reject changes that would alter the token tree after lowering.
pub fn format_source(source: &str) -> Result<String> {
    let mut src = Generated::identity(source.to_owned());
    let tokens = scan(&mut src)?;
    let mut printer = Printer {
        source,
        out: String::with_capacity(source.len()),
        newline: if source
            .split_once('\n')
            .is_some_and(|(line, _)| line.ends_with('\r'))
        {
            "\r\n"
        } else {
            "\n"
        },
    };
    printer.sequence(
        Tokens {
            src: &src,
            items: &tokens,
        },
        0,
        source.len(),
        0,
        None,
    );
    while printer.out.ends_with(['\r', '\n', ' ', '\t']) {
        printer.out.pop();
    }
    if !printer.out.is_empty() {
        printer.out.push_str(printer.newline);
    }
    let mut before = compile(source)?;
    if source != printer.out {
        let mut after = compile(&printer.out).map_err(|_| unsafe_edit())?;
        let a = scan(&mut before)?;
        let b = scan(&mut after)?;
        if !equivalent(&before, &a, &after, &b) {
            return Err(unsafe_edit());
        }
    }
    Ok(printer.out)
}

fn unsafe_edit() -> Diagnostic {
    Diagnostic::new(
        "BPP401",
        0,
        "formatting would change generated tokens; leaving input unchanged",
    )
}

fn equivalent(a: &Generated, left: &[Token], b: &Generated, right: &[Token]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(x, y)| match (&x.kind, &y.kind) {
                (Kind::Group(c, p), Kind::Group(d, q)) => c == d && equivalent(a, p, b, q),
                _ => x.text(a) == y.text(b),
            })
}

struct Printer<'a> {
    source: &'a str,
    out: String,
    newline: &'static str,
}

impl Printer<'_> {
    fn multiline(&self, token: &Token) -> bool {
        if self.source[token.span()].contains('\n') {
            return true;
        }
        if let Kind::Group(c, children) = &token.kind {
            return children
                .iter()
                .any(|t| (*c == b'{' && &self.source[t.span()] == ";") || self.multiline(t));
        }
        false
    }

    fn sequence(
        &mut self,
        t: Tokens<'_>,
        start: usize,
        end: usize,
        level: usize,
        group: Option<(u8, bool)>,
    ) {
        let braces = matches!(group, Some((b'{', _)));
        let block = group.is_none() || braces;
        let multiline = group.is_some_and(|(_, m)| m);
        let depth = level + usize::from(multiline);
        let kinds = spacing_kinds(t);
        let mut previous = start;
        for (i, token) in t.items.iter().enumerate() {
            let continuation = matches!(t.at(i), "|>" | "??" | "&&" | "||" | "::") && t.newline(i);
            let indent = depth + usize::from(continuation);
            let space = if i == 0 { braces } else { spaced(t, &kinds, i) };
            let force = if i == 0 {
                multiline
            } else {
                block && t.at(i - 1) == ";"
            };
            self.gap(previous, token.start, indent, depth, space, force);
            if let Kind::Group(c, _) = &token.kind {
                self.out.push(char::from(*c));
                self.sequence(
                    t.nested(token),
                    token.start + 1,
                    token.end - 1,
                    indent,
                    Some((*c, self.multiline(token))),
                );
                self.out
                    .push(char::from(self.source.as_bytes()[token.end - 1]));
            } else {
                // A literal may contain interpolation groups, significant spaces,
                // raw newlines or embedded syntax. Leave the entire token alone.
                self.out.push_str(&self.source[token.span()]);
            }
            previous = token.end;
        }
        self.gap(
            previous,
            end,
            level,
            depth,
            braces && t.len() > 0,
            multiline,
        );
    }

    fn separate(&mut self, breaks: usize, depth: usize, space: bool) {
        if self.out.is_empty() {
            return;
        }
        if breaks > 0 {
            for _ in 0..breaks.min(2) {
                self.out.push_str(self.newline);
            }
            self.out.push_str(&"    ".repeat(depth));
        } else if space {
            self.out.push(' ');
        }
    }

    // Only comments and whitespace can appear in the gap between two tokens.
    fn gap(
        &mut self,
        mut p: usize,
        end: usize,
        indent: usize,
        comment_indent: usize,
        space: bool,
        force: bool,
    ) {
        let bytes = self.source.as_bytes();
        let mut comment = false;
        loop {
            let mut breaks = 0;
            while p < end && bytes[p].is_ascii_whitespace() {
                breaks += usize::from(bytes[p] == b'\n');
                p += 1;
            }
            if p == end {
                self.separate(breaks.max(usize::from(force)), indent, comment || space);
                return;
            }
            self.separate(breaks, comment_indent, true);
            let start = p;
            if self.source[p..end].starts_with("//") {
                p += self.source[p..end].find('\n').unwrap_or(end - p);
                self.out
                    .push_str(self.source[start..p].trim_end_matches(['\r', ' ', '\t']));
            } else {
                debug_assert!(self.source[p..end].starts_with("/*"));
                p += 2;
                let mut nest = 1;
                while p < end && nest > 0 {
                    match bytes.get(p..p + 2) {
                        Some(b"/*") => {
                            nest += 1;
                            p += 2;
                        }
                        Some(b"*/") => {
                            nest -= 1;
                            p += 2;
                        }
                        _ => p += 1,
                    }
                }
                self.out.push_str(&self.source[start..p]);
            }
            comment = true;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Role {
    #[default]
    Normal,
    GenericStart,
    GenericEnd,
    Prefix,
    Joined,
}

fn prefix_context(word: &str) -> bool {
    matches!(
        word,
        "" | "="
            | ":="
            | ":"
            | ","
            | ";"
            | "=>"
            | "return"
            | "fail"
            | "yield"
            | "then"
            | "else"
            | "if"
            | "while"
            | "in"
            | "is"
            | "match"
            | "guard"
            | "let"
            | "move"
            | "mut"
            | "assert"
            | "for"
            | "break"
            | "repeat"
            | "as"
            | "view"
            | "needs"
            | "fails"
            | "+"
            | "-"
            | "*"
            | "/"
            | "%"
            | "!"
            | "=="
            | "!="
            | ">="
            | "<="
            | ">"
            | "<"
            | "&&"
            | "||"
            | "|"
            | "|>"
            | "&"
            | "^"
            | "??"
            | "->"
            | "+="
            | "-="
            | "*="
            | "/="
            | ".."
    )
}

fn spacing_kinds(t: Tokens<'_>) -> Vec<Role> {
    let mut roles = vec![Role::Normal; t.len()];
    let mut generic = 0;
    for i in 0..t.len() {
        let prev = i.checked_sub(1).map_or("", |j| t.at(j));
        let expr_start = prefix_context(prev) || t.newline(i);
        let word = t.at(i);
        if word == "<"
            && i > 0
            && t.word(i - 1)
            && !t.newline(i)
            && let Ok(close) = t.angles(i)
            && (t.group(close, b'(')
                || t.group(close, b'{')
                || matches!(
                    t.at(close),
                    "" | "." | "::" | "," | ";" | ">" | "?" | "=" | "->" | "=>"
                )
                || t.newline(close)
                || prev.starts_with(char::is_uppercase))
            && !t.items[i + 1..close - 1]
                .iter()
                .any(|tok| matches!(tok.text(t.src), ";" | "=" | ":=" | "&&" | "||" | "=>"))
        {
            generic += 1;
            roles[i] = Role::GenericStart;
        } else if word == ">" && generic > 0 {
            generic -= 1;
            roles[i] = Role::GenericEnd;
        } else if matches!(word, "<" | ">") && word == prev && t.before(i).is_empty() {
            roles[i] = Role::Joined;
        } else if matches!(word, "+" | "-")
            && prev.starts_with(|c: char| c.is_ascii_digit())
            && prev.ends_with(['e', 'E'])
            && t.before(i).is_empty()
            && t.at(i + 1).starts_with(|c: char| c.is_ascii_digit())
            && t.before(i + 1).is_empty()
        {
            roles[i] = Role::Joined;
            roles[i + 1] = Role::Joined;
        } else if matches!(word, "!" | "~")
            || (matches!(word, "-" | "+" | "&" | "*" | "?")
                && expr_start
                && roles.get(i.wrapping_sub(1)) != Some(&Role::GenericEnd))
        {
            roles[i] = Role::Prefix;
        }
    }
    roles
}

fn spaced(t: Tokens<'_>, roles: &[Role], i: usize) -> bool {
    let a = t.at(i - 1);
    let b = t.at(i);
    if matches!(
        roles[i],
        Role::GenericStart | Role::GenericEnd | Role::Joined
    ) || matches!(roles[i - 1], Role::GenericStart | Role::Prefix)
    {
        // Keep adjacent operators distinct, e.g. - -1 must not become --1.
        return (a == "-" && b == "-") || (a == "+" && b == "+") || (a == "&" && b == "&");
    }
    if b == ".." && prefix_context(a) {
        return true;
    }
    if matches!(a, "." | "::" | "@" | ".." | "..=")
        || matches!(b, "," | ";" | ":" | "::" | ".." | "..=" | "++" | "--")
        || (b == "?" && roles[i] != Role::Prefix)
    {
        return false;
    }
    if b == "." {
        return prefix_context(a) && roles[i - 1] != Role::GenericEnd;
    }
    if t.group(i, b'(') || t.group(i, b'[') {
        return !(roles[i - 1] == Role::GenericEnd
            || (t.word(i - 1) && !prefix_context(a))
            || t.group(i - 1, b'(')
            || t.group(i - 1, b'[')
            || matches!(a, "?" | "#"));
    }
    true
}
