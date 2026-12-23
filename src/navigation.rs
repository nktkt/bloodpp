//! Lexical bindings and package declarations for editor navigation. Resolution
//! is deliberately conservative when several receivers could match a name.
use crate::{Generated, Result, Token, Tokens, declarations, lex::Kind, scan};
use std::{collections::BTreeMap, ops::Range};

/// UTF-8 byte location in one indexed document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub uri: String,
    pub span: Range<usize>,
}

#[derive(Clone, Debug)]
struct Binding {
    name: String,
    span: Range<usize>,
    // Locals become visible only after the initializer, and disappear at
    // the close of their enclosing block. Items span a namespace instead.
    visible: Option<Range<usize>>,
    receiver: Option<String>,
    ty: Option<String>,
}

#[derive(Debug)]
struct Word {
    name: String,
    span: Range<usize>,
    qualifier: Option<String>,
}

#[derive(Default)]
struct File {
    namespace: String,
    bindings: Vec<Binding>,
    words: Vec<Word>,
}

impl File {
    fn local(&self, name: &str, pos: usize) -> Option<&Binding> {
        self.bindings
            .iter()
            .filter(|b| b.name == name && b.visible.as_ref().is_some_and(|r| r.contains(&pos)))
            .max_by_key(|b| (b.visible.as_ref().unwrap().start, b.span.start))
    }

    fn bind(
        &mut self,
        src: &Generated,
        token: &Token,
        visible: Option<Range<usize>>,
        receiver: Option<&str>,
        ty: Option<String>,
    ) {
        let name = token.text(src);
        if !token.is_word()
            || matches!(
                name,
                "_" | "mut" | "move" | "ref" | "priv" | "pub" | "view" | "let"
            )
        {
            return;
        }
        self.bindings.push(Binding {
            name: name.to_owned(),
            span: token.span(),
            visible,
            receiver: receiver.map(str::to_owned),
            ty,
        });
    }

    fn parameters(&mut self, t: Tokens<'_>, scope: Range<usize>) {
        for i in 0..t.len() {
            if t.word(i) && t.at(i + 1) == ":" {
                self.bind(
                    t.src,
                    &t.items[i],
                    Some(scope.clone()),
                    None,
                    type_hint(t, i + 2),
                );
            }
        }
    }

    fn pattern(&mut self, t: Tokens<'_>, scope: Range<usize>) {
        for (i, item) in t.items.iter().enumerate() {
            if item.is_word()
                && !(i > 0 && matches!(t.at(i - 1), "." | "::"))
                && !matches!(t.at(i), "true" | "false" | "is" | "else" | "in" | "as")
                && t.at(i + 1) != ":"
                && !item.text(t.src).starts_with(char::is_uppercase)
            {
                self.bind(t.src, item, Some(scope.clone()), None, None);
            } else if matches!(item.kind, Kind::Group(..)) {
                self.pattern(t.nested(item), scope.clone());
            }
        }
    }

    fn bindings(&mut self, t: Tokens<'_>, end: usize, owner: Option<&str>, members: bool) {
        let mut i = 0;
        while i < t.len() {
            let word = t.at(i);
            let tok = &t.items[i];
            match word {
                "namespace" if t.word(i + 1) => {
                    let mut n = i + 1;
                    while matches!(t.at(n + 1), "." | "::") && t.word(n + 2) {
                        n += 2;
                    }
                    self.namespace = t.src.text[t.start(i + 1)..t.items[n].end].replace("::", ".");
                }
                "class" | "extend" | "struct" | "enum" | "trait" | "service" if t.word(i + 1) => {
                    let ty = t.at(i + 1);
                    if word != "extend" {
                        self.bind(t.src, &t.items[i + 1], None, None, None);
                    }
                    let mut next = t.angles(i + 2).unwrap_or(i + 2);
                    if t.group(next, b'(') {
                        let fields = t.nested(&t.items[next]);
                        self.fields(fields, ty);
                        next += 1;
                    }
                    if t.group(next, b'{') {
                        let body = &t.items[next];
                        self.bindings(t.nested(body), body.end - 1, Some(ty), true);
                        i = next;
                    }
                }
                "fn" if t.word(i + 1) => {
                    let mut name = i + 1;
                    while matches!(t.at(name + 1), "." | "::") && t.word(name + 2) {
                        name += 2;
                    }
                    let receiver = if name > i + 1 {
                        Some(t.at(name - 2))
                    } else {
                        owner
                    };
                    self.bind(t.src, &t.items[name], None, receiver, None);
                    if let Ok(Some(f)) = declarations::function(t, i) {
                        let last = t.items[f.end - 1].end;
                        let args = &t.items[f.args];
                        self.parameters(t.nested(args), args.end..last);
                        if f.arrow {
                            self.bindings(
                                Tokens {
                                    src: t.src,
                                    items: &t.items[f.body + 1..f.end],
                                },
                                last,
                                receiver,
                                false,
                            );
                        } else {
                            let body = &t.items[f.body];
                            self.bindings(t.nested(body), body.end - 1, receiver, false);
                        }
                        i = f.end - 1;
                    }
                }
                "test" if t.group(i + 2, b'(') && t.group(i + 3, b'{') => {
                    let params = &t.items[i + 2];
                    let body = &t.items[i + 3];
                    self.parameters(t.nested(params), body.start..body.end);
                }
                "const" | "type" if t.word(i + 1) => {
                    self.bind(t.src, &t.items[i + 1], None, owner, None);
                }
                "let" => {
                    let mut p = i + 1;
                    if matches!(t.at(p), "mut" | "move") {
                        p += 1;
                    }
                    let eq = (p..t.len())
                        .take_while(|&j| j == p || (!t.newline(j) && t.at(j) != ";"))
                        .find(|&j| t.at(j) == "=");
                    if let Some(eq) = eq {
                        let scope = until_next(t, eq + 1, end)..end;
                        if t.word(p) && (p + 1 == eq || t.at(p + 1) == ":") {
                            let hint = if t.at(p + 1) == ":" {
                                type_hint(t, p + 2)
                            } else {
                                value_hint(t, eq + 1)
                            };
                            self.bind(t.src, &t.items[p], Some(scope), None, hint);
                        } else {
                            self.pattern(
                                Tokens {
                                    src: t.src,
                                    items: &t.items[p..eq],
                                },
                                scope,
                            );
                        }
                    }
                }
                "for" | "repeat" | "is" => {
                    if let Some(body) = (i + 1..t.len())
                        .take_while(|&j| t.at(j) != ";")
                        .find(|&j| t.group(j, b'{'))
                    {
                        let block = &t.items[body];
                        let scope = block.start + 1..block.end - 1;
                        if word == "repeat" && body >= i + 3 && t.at(body - 2) == "as" {
                            self.bind(
                                t.src,
                                &t.items[body - 1],
                                Some(scope),
                                None,
                                Some("u64".into()),
                            );
                        } else if word == "for"
                            && let Some(k) = (i + 1..body).find(|&j| t.at(j) == "in")
                        {
                            self.pattern(
                                Tokens {
                                    src: t.src,
                                    items: &t.items[i + 1..k],
                                },
                                scope,
                            );
                        } else if word == "is" {
                            let last = (i + 1..body)
                                .find(|&j| matches!(t.at(j), "&&" | "||"))
                                .unwrap_or(body);
                            self.pattern(
                                Tokens {
                                    src: t.src,
                                    items: &t.items[i + 1..last],
                                },
                                t.start(last)..block.end,
                            );
                        }
                    }
                }
                "=>" if i > 0 => {
                    let first = (0..i).rev().find(|&j| t.at(j) == ",").map_or(0, |j| j + 1);
                    let last = (i + 1..t.len())
                        .find(|&j| t.at(j) == ",")
                        .map_or(end, |j| t.start(j));
                    let guard = (first..i)
                        .find(|&j| matches!(t.at(j), "if" | "->"))
                        .unwrap_or(i);
                    let scope = t.start(guard)..last;
                    if t.group(first, b'(') && first + 1 == guard {
                        let pattern = t.nested(&t.items[first]);
                        if (0..pattern.len()).any(|j| pattern.at(j) == ":") {
                            self.parameters(pattern, scope);
                        } else {
                            self.pattern(pattern, scope);
                        }
                    } else if first < guard {
                        self.pattern(
                            Tokens {
                                src: t.src,
                                items: &t.items[first..guard],
                            },
                            scope,
                        );
                    }
                }
                _ if tok.is_word() && t.at(i + 1) == ":=" => {
                    self.bind(
                        t.src,
                        tok,
                        Some(until_next(t, i + 2, end)..end),
                        None,
                        value_hint(t, i + 2),
                    );
                }
                _ if members && tok.is_word() && t.at(i + 1) == ":" => {
                    self.bind(t.src, tok, None, owner, type_hint(t, i + 2));
                }
                _ if matches!(tok.kind, Kind::Group(..)) => {
                    self.bindings(t.nested(tok), tok.end - 1, owner, false);
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn fields(&mut self, t: Tokens<'_>, owner: &str) {
        for i in 0..t.len() {
            if t.word(i) && t.at(i + 1) == ":" {
                self.bind(t.src, &t.items[i], None, Some(owner), type_hint(t, i + 2));
            }
        }
    }

    fn words(&mut self, t: Tokens<'_>, owner: Option<&str>) {
        let mut class_body = BTreeMap::new();
        for (i, tok) in t.items.iter().enumerate() {
            if matches!(t.at(i), "class" | "extend" | "struct" | "enum" | "trait") && t.word(i + 1)
            {
                let mut j = t.angles(i + 2).unwrap_or(i + 2);
                if t.group(j, b'(') {
                    j += 1;
                }
                if t.group(j, b'{') {
                    class_body.insert(j, t.at(i + 1));
                }
            }
            match &tok.kind {
                Kind::Word => {
                    let name = t.at(i);
                    let qualifier = if i > 0 && matches!(t.at(i - 1), "." | "::") {
                        let left = if i >= 2 && t.word(i - 2) {
                            t.at(i - 2)
                        } else {
                            ""
                        };
                        Some(
                            if matches!(left, "this" | "Self") {
                                owner.unwrap_or(left)
                            } else {
                                left
                            }
                            .to_owned(),
                        )
                    } else if t.at(i + 1) == ":" {
                        Some(String::new())
                    } else {
                        None
                    };
                    let name = if matches!(name, "this" | "Self") {
                        owner.unwrap_or(name)
                    } else {
                        name
                    };
                    self.words.push(Word {
                        name: name.to_owned(),
                        span: tok.span(),
                        qualifier,
                    });
                }
                Kind::Group(..) => self.words(t.nested(tok), class_body.get(&i).copied().or(owner)),
                Kind::Literal(groups) if tok.text(t.src).starts_with('"') => {
                    let mut p = tok.start;
                    for group in groups {
                        self.short_interpolation(t.src, p, group.start - 1);
                        self.words(t.nested(group), owner);
                        p = group.end;
                    }
                    self.short_interpolation(t.src, p, tok.end);
                }
                _ => {}
            }
        }
    }

    fn short_interpolation(&mut self, src: &Generated, mut i: usize, end: usize) {
        let bytes = src.text.as_bytes();
        while i < end {
            if bytes[i] == b'\\' || bytes[i..end].starts_with(b"$$") {
                i += 2;
                continue;
            }
            if bytes[i] != b'$' {
                i += 1;
                continue;
            }
            i += 1;
            let start = i;
            while i < end
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] >= 128)
            {
                i += 1;
            }
            if i > start {
                self.words.push(Word {
                    name: src.text[start..i].to_owned(),
                    span: start..i,
                    qualifier: None,
                });
            }
        }
    }
}

fn until_next(t: Tokens<'_>, start: usize, end: usize) -> usize {
    for j in start..t.len() {
        if t.at(j) == ";"
            || (j > start
                && t.newline(j)
                && !matches!(t.at(j), "|>" | "." | "else" | "catch" | "??")
                && !matches!(
                    t.at(j - 1),
                    "|>" | "+" | "-" | "*" | "/" | "&&" | "||" | "??"
                ))
        {
            return t.start(j);
        }
    }
    end
}

fn type_hint(t: Tokens<'_>, mut i: usize) -> Option<String> {
    if matches!(t.at(i), "mut" | "move" | "view" | "new") {
        i += 1;
    }
    while matches!(t.at(i + 1), "." | "::") && t.word(i + 2) && t.at(i + 2) != "new" {
        i += 2;
    }
    t.word(i).then(|| t.at(i).to_owned())
}

fn value_hint(t: Tokens<'_>, i: usize) -> Option<String> {
    type_hint(t, i).filter(|s| s.starts_with(char::is_uppercase))
}

/// An index for a single package or workspace. Documents may be unsaved.
#[derive(Default)]
pub struct Navigation {
    files: BTreeMap<String, File>,
}

impl Navigation {
    pub fn add(&mut self, uri: &str, source: &str) -> Result<()> {
        let mut src = Generated::identity(source.to_owned());
        let tokens = scan(&mut src)?;
        let t = Tokens {
            src: &src,
            items: &tokens,
        };
        let mut file = File::default();
        file.bindings(t, source.len(), None, false);
        file.words(t, None);
        self.files.insert(uri.to_owned(), file);
        Ok(())
    }

    fn word(&self, uri: &str, at: usize) -> Option<&Word> {
        let file = self.files.get(uri)?;
        file.words
            .iter()
            .find(|w| w.span.contains(&at))
            .or_else(|| file.words.iter().find(|w| w.span.end == at))
    }

    fn resolve<'a>(&'a self, uri: &'a str, word: &Word) -> Option<(&'a str, &'a Binding)> {
        let file = self.files.get(uri)?;
        let at = word.span.start;
        if let Some(b) = file.bindings.iter().find(|b| b.span == word.span) {
            return Some((uri, b));
        }
        if word.qualifier.is_none()
            && let Some(local) = file.local(&word.name, at)
        {
            return Some((uri, local));
        }
        let qualifier = word.qualifier.as_deref();
        let hint = qualifier.map(|q| file.local(q, at).and_then(|b| b.ty.as_deref()).unwrap_or(q));
        let mut named = vec![];
        let mut fallback = vec![];
        for (uri, other) in &self.files {
            for decl in &other.bindings {
                if decl.visible.is_some() || decl.name != word.name {
                    continue;
                }
                let entry = (uri.as_str(), decl);
                match (hint, decl.receiver.as_deref()) {
                    (None, None) if other.namespace == file.namespace => named.push(entry),
                    (Some(q), None)
                        if q == other.namespace || other.namespace.ends_with(&format!(".{q}")) =>
                    {
                        named.push(entry)
                    }
                    (Some(q), Some(owner)) if q == owner => named.push(entry),
                    (Some(q), Some(_)) if q.is_empty() || file.local(q, at).is_some() => {
                        fallback.push(entry)
                    }
                    _ => {}
                }
            }
        }
        if named.is_empty() {
            named = fallback;
        }
        (named.len() == 1).then(|| named[0])
    }

    /// Find a declaration from either a definition or a use.
    pub fn definition(&self, uri: &str, at: usize) -> Option<Site> {
        let (uri, binding) = self.resolve(uri, self.word(uri, at)?)?;
        Some(Site {
            uri: uri.to_owned(),
            span: binding.span.clone(),
        })
    }

    pub fn references(&self, uri: &str, at: usize, include_declaration: bool) -> Vec<Site> {
        let Some((_, target)) = self.word(uri, at).and_then(|w| self.resolve(uri, w)) else {
            return vec![];
        };
        let mut results = vec![];
        for (doc, file) in &self.files {
            if target.visible.is_some() && doc != uri {
                continue;
            }
            for word in &file.words {
                if word.name == target.name
                    && (include_declaration
                        || word.span != target.span
                        || !file.bindings.iter().any(|b| std::ptr::eq(b, target)))
                    && self
                        .resolve(doc, word)
                        .is_some_and(|(_, b)| std::ptr::eq(b, target))
                {
                    results.push(Site {
                        uri: doc.clone(),
                        span: word.span.clone(),
                    });
                }
            }
        }
        results
    }

    /// Only offer rename for a resolved lexical binding. In particular, a
    /// same-named method, record label or field is never a local reference.
    pub fn rename_span(&self, uri: &str, at: usize) -> Option<Range<usize>> {
        let word = self.word(uri, at)?;
        let (_, binding) = self.resolve(uri, word)?;
        binding.visible.as_ref()?;
        Some(word.span.clone())
    }

    pub fn rename(
        &self,
        uri: &str,
        at: usize,
        new_name: &str,
    ) -> std::result::Result<Vec<Site>, &'static str> {
        let (_, target) = self
            .word(uri, at)
            .and_then(|w| self.resolve(uri, w))
            .ok_or("No binding at this position")?;
        let scope = target
            .visible
            .as_ref()
            .ok_or("Rename is available for local variables and parameters")?;
        if !valid_name(new_name) {
            return Err("Expected a non-keyword Blood identifier (1–128 bytes)");
        }
        let file = &self.files[uri];
        if new_name != target.name
            && (file.bindings.iter().any(|b| {
                b.name == new_name
                    && b.visible
                        .as_ref()
                        .is_some_and(|r| r.start < scope.end && scope.start < r.end || r == scope)
            }) || file.words.iter().any(|w| {
                w.name == new_name && w.qualifier.is_none() && scope.contains(&w.span.start)
            }))
        {
            return Err("The new name conflicts with another binding or would capture a reference");
        }
        Ok(self.references(uri, at, true))
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && (name.as_bytes()[0].is_ascii_alphabetic() || name.starts_with('_'))
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && !matches!(
            name,
            "_" | "as"
                | "assert"
                | "break"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "else"
                | "enum"
                | "extend"
                | "fail"
                | "fails"
                | "false"
                | "fn"
                | "for"
                | "from"
                | "guard"
                | "if"
                | "impl"
                | "in"
                | "is"
                | "layer"
                | "let"
                | "loop"
                | "match"
                | "move"
                | "mut"
                | "namespace"
                | "needs"
                | "new"
                | "priv"
                | "provide"
                | "pub"
                | "repeat"
                | "return"
                | "Self"
                | "service"
                | "static"
                | "struct"
                | "test"
                | "this"
                | "trait"
                | "true"
                | "try"
                | "type"
                | "use"
                | "view"
                | "while"
        )
}
