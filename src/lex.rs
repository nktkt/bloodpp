//! Lossless byte spans with a delimiter tree. Gaps hold whitespace and line
//! comments. Strings own only their interpolation groups, never literal tokens.

use crate::{Diagnostic, Generated};
use std::ops::Range;

#[derive(Debug)]
pub(crate) struct Token {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

#[derive(Debug)]
pub(crate) enum Kind {
    Word,
    Atom,
    Group(u8, Vec<Token>),
    Literal(Vec<Token>),
}

impl Token {
    pub fn text<'a>(&self, src: &'a Generated) -> &'a str {
        &src.text[self.start..self.end]
    }
    pub fn span(&self) -> Range<usize> {
        self.start..self.end
    }
    pub fn is_word(&self) -> bool {
        matches!(self.kind, Kind::Word)
    }
    pub fn group(&self, open: u8) -> Option<&[Token]> {
        match &self.kind {
            Kind::Group(c, children) if *c == open => Some(children),
            _ => None,
        }
    }
    pub fn children(&self) -> &[Token] {
        match &self.kind {
            Kind::Group(_, items) | Kind::Literal(items) => items,
            _ => &[],
        }
    }
}

struct Lexer<'a> {
    src: &'a Generated,
    pos: usize,
    comments: Vec<Range<usize>>,
}

type Result<T> = std::result::Result<T, Diagnostic>;

pub(crate) fn scan(src: &mut Generated) -> Result<Vec<Token>> {
    let mut lexer = Lexer {
        src,
        pos: 0,
        comments: Vec::new(),
    };
    let tokens = lexer.sequence(None, 0)?;
    // Preserve both byte offsets and newlines, even for nested block comments.
    if !lexer.comments.is_empty() {
        let comments = lexer.comments;
        let mut bytes = std::mem::take(&mut src.text).into_bytes();
        for span in comments {
            for b in &mut bytes[span] {
                if !matches!(*b, b'\n' | b'\r') {
                    *b = b' ';
                }
            }
        }
        src.text = String::from_utf8(bytes).expect("masked whole UTF-8 comments");
    }
    Ok(tokens)
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.src.text[self.pos..]
    }
    fn byte(&self) -> Option<u8> {
        self.src.text.as_bytes().get(self.pos).copied()
    }
    fn advance(&mut self) {
        if let Some(c) = self.rest().chars().next() {
            self.pos += c.len_utf8();
        }
    }
    fn sequence(&mut self, close: Option<(usize, u8)>, depth: usize) -> Result<Vec<Token>> {
        if depth > 160 {
            return Err(self
                .src
                .error("BPP001", self.pos, "nesting exceeds 160 levels"));
        }
        let mut result = Vec::new();
        while let Some(b) = self.byte() {
            let start = self.pos;
            if b.is_ascii_whitespace() {
                self.pos += 1;
                continue;
            }
            if self.rest().starts_with("//") {
                self.pos += self.rest().find('\n').unwrap_or(self.rest().len());
                continue;
            }
            if self.rest().starts_with("/*") {
                self.block_comment()?;
                continue;
            }
            if matches!(b, b')' | b']' | b'}') {
                if close.is_some_and(|(_, end)| b == end) {
                    self.pos += 1;
                    return Ok(result);
                }
                return Err(self.src.error(
                    "BPP002",
                    start,
                    format!("unexpected closing delimiter '{}'", char::from(b)),
                ));
            }
            let kind = if let Some((prefix, hashes)) = raw_prefix(self.rest()) {
                self.pos += prefix;
                let terminator = format!("\"{}", "#".repeat(hashes));
                let Some(n) = self.rest().find(&terminator) else {
                    return Err(self.src.error("BPP003", start, "unterminated raw string"));
                };
                self.pos += n + terminator.len();
                Kind::Literal(Vec::new())
            } else if b == b'"' || b == b'\'' || self.rest().starts_with("b\"") {
                self.quoted(depth)?
            } else if matches!(b, b'(' | b'[' | b'{') {
                self.pos += 1;
                let end = match b {
                    b'(' => b')',
                    b'[' => b']',
                    _ => b'}',
                };
                Kind::Group(b, self.sequence(Some((start, end)), depth + 1)?)
            } else if b.is_ascii_alphabetic() || b == b'_' || b >= 128 {
                if self.rest().starts_with("r#") {
                    self.pos += 2;
                } else {
                    self.advance();
                }
                while self
                    .byte()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_' || c >= 128)
                {
                    self.advance();
                }
                Kind::Word
            } else {
                const MULTI: &[&str] = &[
                    "..=", "=>", "->", "|>", "++", "--", ":=", "::", "??", "==", "!=", "<=", ">=",
                    "+=", "-=", "*=", "/=", "%=", "&&", "||", "&=", "|=", "^=", "..",
                ];
                if let Some(op) = MULTI.iter().find(|op| self.rest().starts_with(**op)) {
                    self.pos += op.len();
                } else if b.is_ascii_digit() {
                    while self
                        .byte()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
                    {
                        self.pos += 1;
                    }
                } else {
                    self.pos += 1;
                }
                Kind::Atom
            };
            result.push(Token {
                start,
                end: self.pos,
                kind,
            });
        }
        if let Some((at, end)) = close {
            return Err(self.src.error(
                "BPP004",
                at,
                format!("unclosed delimiter, expected '{}'", char::from(end)),
            ));
        }
        Ok(result)
    }

    fn block_comment(&mut self) -> Result<()> {
        let start = self.pos;
        self.pos += 2;
        let mut n = 1;
        while self.byte().is_some() {
            if self.rest().starts_with("/*") {
                self.pos += 2;
                n += 1;
            } else if self.rest().starts_with("*/") {
                self.pos += 2;
                n -= 1;
                if n == 0 {
                    self.comments.push(start..self.pos);
                    return Ok(());
                }
            } else {
                self.advance();
            }
        }
        Err(self
            .src
            .error("BPP005", start, "unterminated block comment"))
    }

    fn quoted(&mut self, depth: usize) -> Result<Kind> {
        let start = self.pos;
        let bytes = self.byte() == Some(b'b');
        if bytes {
            self.pos += 1;
        }
        let delim = if self.rest().starts_with("\"\"\"") {
            "\"\"\""
        } else if self.byte() == Some(b'\'') {
            "'"
        } else {
            "\""
        };
        self.pos += delim.len();
        let mut interpolations = Vec::new();
        while self.byte().is_some() {
            if self.rest().starts_with(delim) {
                self.pos += delim.len();
                return Ok(Kind::Literal(interpolations));
            }
            if self.byte() == Some(b'\\') {
                self.pos += 1;
                self.advance();
            } else if self.rest().starts_with("$$") {
                // Blood escapes a dollar sign by doubling it, including before '{'.
                self.pos += 2;
            } else if !bytes && delim != "'" && self.rest().starts_with("${") {
                let open = self.pos + 1;
                self.pos += 2;
                let children = self.sequence(Some((open, b'}')), depth + 1)?;
                interpolations.push(Token {
                    start: open,
                    end: self.pos,
                    kind: Kind::Group(b'{', children),
                });
            } else {
                self.advance();
            }
        }
        Err(self
            .src
            .error("BPP006", start, "unterminated quoted literal"))
    }
}

// Number of bytes through the opening quote, and number of closing hashes.
fn raw_prefix(text: &str) -> Option<(usize, usize)> {
    let tail = text.strip_prefix("br").or_else(|| text.strip_prefix('r'))?;
    let hashes = tail.bytes().take_while(|&b| b == b'#').count();
    (tail.as_bytes().get(hashes) == Some(&b'"'))
        .then_some((text.len() - tail.len() + hashes + 1, hashes))
}
