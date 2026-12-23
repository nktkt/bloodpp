//! Blood++ source-to-source compiler. No file I/O or subprocesses in this layer.
//! Each pass works against immutable input and composes its source map.

mod declarations;
mod expressions;
mod format;
mod fragment;
mod lex;
pub mod navigation;
mod outline;
mod source;

pub use format::format_source;
pub use fragment::{Fragment, default_numbers, fragment};
pub use outline::{Symbol, SymbolKind, outline};

use lex::{Token, scan};
pub use source::{Diagnostic, Generated, Segment, line_col};

type Result<T> = std::result::Result<T, Diagnostic>;

/// Translate a UTF-8 Blood++ compilation unit to ordinary Blood.
///
/// ```
/// let unit = bloodpp::compile("fn square(n: i64) -> i64 => n * n").unwrap();
/// assert_eq!(unit.text, "fn square(n: i64) -> i64 { n * n }");
/// assert_eq!(unit.original_offset(unit.text.find("n * n").unwrap()), 28);
/// ```
pub fn compile(text: &str) -> Result<Generated> {
    let mut src = Generated::identity(text.to_owned());
    let tokens = scan(&mut src)?;
    let mut decls = declarations::lower(&src, &tokens)?;
    let tokens = scan(&mut decls)?;
    let mut body = expressions::lower(&decls, &tokens)?;
    let tokens = scan(&mut body)?;
    expressions::pipelines(&body, &tokens)
}

/// Infer the package and fully qualified entry point of a standalone source.
pub fn entry_point(generated: &Generated) -> Result<(String, String)> {
    let mut source = generated.clone();
    let tokens = scan(&mut source)?;
    let t = Tokens {
        src: &source,
        items: &tokens,
    };
    let mut namespace = String::new();
    for i in 0..tokens.len() {
        if t.at(i) == "namespace" && t.word(i + 1) {
            namespace = t.at(i + 1).to_owned();
            let mut j = i + 2;
            while t.at(j) == "." && t.word(j + 1) {
                namespace.push('.');
                namespace.push_str(t.at(j + 1));
                j += 2;
            }
        }
        if t.at(i) == "fn" && t.at(i + 1) == "main" && t.group(i + 2, b'(') {
            break;
        }
    }
    let package = namespace
        .split('.')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("app");
    let entry = if namespace.is_empty() {
        "main".to_owned()
    } else {
        format!("{namespace}.main")
    };
    Ok((package.to_owned(), entry))
}

#[derive(Clone, Copy)]
struct Tokens<'a> {
    src: &'a Generated,
    items: &'a [Token],
}

impl<'a> Tokens<'a> {
    fn len(self) -> usize {
        self.items.len()
    }
    fn at(self, i: usize) -> &'a str {
        self.items.get(i).map_or("", |t| t.text(self.src))
    }
    fn word(self, i: usize) -> bool {
        self.items.get(i).is_some_and(Token::is_word)
    }
    fn group(self, i: usize, open: u8) -> bool {
        self.items.get(i).is_some_and(|t| t.group(open).is_some())
    }
    fn start(self, i: usize) -> usize {
        self.items
            .get(i)
            .map_or_else(|| self.items.last().map_or(0, |x| x.end), |x| x.start)
    }
    fn before(self, i: usize) -> &'a str {
        if i == 0 || i >= self.len() {
            ""
        } else {
            &self.src.text[self.items[i - 1].end..self.items[i].start]
        }
    }
    fn newline(self, i: usize) -> bool {
        self.before(i).contains('\n')
    }
    fn nested(self, token: &'a Token) -> Self {
        Self {
            src: self.src,
            items: token.children(),
        }
    }
    fn error(self, code: &'static str, i: usize, msg: impl Into<String>) -> Diagnostic {
        self.src.error(code, self.start(i), msg)
    }
    fn angles(self, i: usize) -> Result<usize> {
        if self.at(i) != "<" {
            return Ok(i);
        }
        let mut depth = 0;
        for j in i..self.len() {
            match self.at(j) {
                "<" => depth += 1,
                ">" => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(j + 1);
                    }
                }
                _ => {}
            }
        }
        Err(self.error("BPP101", i, "unclosed type parameter list"))
    }
}
