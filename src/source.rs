//! Composable source ranges. A copied run advances byte for byte. Text inserted
//! by a lowering pass points back to the token which triggered the expansion.

use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub offset: usize,
    pub message: String,
}

impl Diagnostic {
    pub(crate) fn new(code: &'static str, offset: usize, message: impl Into<String>) -> Self {
        Self {
            code,
            offset,
            message: message.into(),
        }
    }

    pub fn display(&self, filename: &str, source: &str) -> String {
        let (line, col) = line_col(source, self.offset);
        let snippet = source
            .split('\n')
            .nth(line - 1)
            .unwrap_or("")
            .trim_end_matches('\r');
        let pad: String = snippet
            .chars()
            .take(col - 1)
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        format!(
            "{filename}:{line}:{col}: error[{}]: {}\n  |\n{line} | {snippet}\n  | {pad}^",
            self.code, self.message
        )
    }
}

/// One-based line and Unicode scalar column for a UTF-8 byte offset.
pub fn line_col(source: &str, offset: usize) -> (usize, usize) {
    let mut pos = offset.min(source.len());
    while !source.is_char_boundary(pos) {
        pos -= 1;
    }
    let head = &source[..pos];
    let row = head.bytes().filter(|&b| b == b'\n').count() + 1;
    let line = head.rsplit('\n').next().unwrap_or("");
    (row, line.chars().count() + 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Segment {
    pub generated: usize,
    pub original: usize,
    pub copied: bool,
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Generated {
    pub text: String,
    pub segments: Vec<Segment>,
}

impl Generated {
    pub fn identity(source: String) -> Self {
        Self {
            text: source,
            segments: vec![Segment {
                generated: 0,
                original: 0,
                copied: true,
            }],
        }
    }

    fn index(&self, offset: usize) -> usize {
        self.segments
            .partition_point(|s| s.generated <= offset)
            .saturating_sub(1)
    }

    /// Map a byte offset in the emitted Blood file to the input file.
    pub fn original_offset(&self, offset: usize) -> usize {
        let pos = offset.min(self.text.len());
        let Some(s) = self.segments.get(self.index(pos)) else {
            return 0;
        };
        s.original + if s.copied { pos - s.generated } else { 0 }
    }

    fn push(&mut self, text: &str, original: usize, copied: bool) {
        if text.is_empty() {
            return;
        }
        let generated = self.text.len();
        if !self.segments.last().is_some_and(|last| {
            last.copied == copied
                && (if copied {
                    last.original + generated - last.generated
                } else {
                    last.original
                }) == original
        }) {
            self.segments.push(Segment {
                generated,
                original,
                copied,
            });
        }
        self.text.push_str(text);
    }

    pub(crate) fn insert(&mut self, src: &Self, at: usize, text: &str) {
        self.push(text, src.original_offset(at), false)
    }

    pub(crate) fn copy(&mut self, src: &Self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let mut pos = range.start;
        let mut i = src.index(pos);
        while pos < range.end {
            let end = src
                .segments
                .get(i + 1)
                .map_or(range.end, |s| range.end.min(s.generated));
            let seg = src.segments[i];
            let orig = seg.original + if seg.copied { pos - seg.generated } else { 0 };
            self.push(&src.text[pos..end], orig, seg.copied);
            pos = end;
            i += 1;
        }
    }

    pub(crate) fn error(
        &self,
        code: &'static str,
        at: usize,
        message: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic::new(code, self.original_offset(at), message)
    }
}
