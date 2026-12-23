//! Stdio LSP with UTF-16 incremental edits and background type checking.
mod check;
mod workspace;

use anyhow::{Context, Result, ensure};
use bloodpp::{Symbol, SymbolKind, compile, outline};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Write},
    ops::Range,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

const KEYWORDS: &[(&str, &str)] = &[
    (
        "class",
        "Declare a value type with fields, a constructor and companion methods.",
    ),
    (
        "extend",
        "Define additional companion methods on an existing type.",
    ),
    ("this", "The implicit receiver of an instance method."),
    ("Self", "The enclosing type, including type arguments."),
    ("new", "Construct a value with Type.new(args)."),
    (
        "fn",
        "Declare a function. A single expression can follow =>.",
    ),
    (
        "static",
        "Define a method with no receiver. A static new replaces the generated constructor.",
    ),
    ("mut", "Take an exclusive mutable borrow."),
    ("move", "Transfer ownership of the value."),
    (
        "repeat",
        "Iterate from zero up to a u64 count. Add 'as i' to name the index.",
    ),
    (
        "guard",
        "Execute the else block when the condition is false.",
    ),
    (
        "|>",
        "Apply a function or .method to the left value. Use _ to choose one argument slot.",
    ),
    (
        ":=",
        "Bind a local with an inferred type, equivalent to let name = value.",
    ),
    ("needs", "Declare the services used by a function."),
    ("fails", "Declare the failures a function can propagate."),
    ("provide", "Supply implementations for services in a block."),
    ("test", "Declare a Blood test, run with bloodpp test."),
];

struct Document {
    version: Value,
    text: String,
    line_starts: Vec<usize>,
    symbols: Vec<Symbol>,
    translation: std::result::Result<bloodpp::Generated, bloodpp::Diagnostic>,
}

impl Document {
    fn new(text: String) -> Self {
        let line_starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let symbols = outline(&text).unwrap_or_default();
        let translation = compile(&text);
        Self {
            version: Value::Null,
            text,
            line_starts,
            symbols,
            translation,
        }
    }

    fn position(&self, offset: usize) -> Value {
        let line = self.line_starts.partition_point(|&x| x <= offset) - 1;
        let line_start = self.line_starts[line];
        let character = self.text[line_start..offset].encode_utf16().count();
        json!({ "line": line, "character": character })
    }

    fn range(&self, span: Range<usize>) -> Value {
        json!({ "start": self.position(span.start), "end": self.position(span.end) })
    }

    fn offset(&self, position: &Value) -> Option<usize> {
        let line = usize::try_from(position["line"].as_u64()?).ok()?;
        let col = usize::try_from(position["character"].as_u64()?).ok()?;
        let start = *self.line_starts.get(line)?;
        let mut u = 0;
        let mut pos = start;
        for c in self.text[start..].chars().take_while(|&c| c != '\n') {
            if u >= col {
                break;
            }
            u += c.len_utf16();
            pos += c.len_utf8();
        }
        (u == col).then_some(pos)
    }

    fn diagnostics(&self) -> Value {
        match &self.translation {
            Ok(_) => json!([]),
            Err(e) => {
                let mut at = self.text.len().min(e.offset);
                while !self.text.is_char_boundary(at) {
                    at -= 1;
                }
                let end = at + self.text[at..].chars().next().map_or(0, char::len_utf8);
                json!([{"range": self.range(at..end), "code": e.code, "message": e.message, "source": "bloodpp", "severity": 1}])
            }
        }
    }

    fn symbol(&self, sym: &Symbol) -> Value {
        let kind = match sym.kind {
            SymbolKind::Class | SymbolKind::Extension => 5,
            SymbolKind::Struct => 23,
            SymbolKind::Method => 6,
            SymbolKind::Enum => 10,
            SymbolKind::Trait => 11,
            SymbolKind::Function | SymbolKind::Test => 12,
        };
        let children: Vec<_> = sym.children.iter().map(|s| self.symbol(s)).collect();
        json!({"name": sym.name, "kind": kind, "range": self.range(sym.span.clone()), "selectionRange": self.range(sym.name_span.clone()), "children": children})
    }

    fn hover(&self, pos: &Value) -> Option<Value> {
        let pos = self.offset(pos)?;
        for &(word, info) in KEYWORDS {
            for start in pos.saturating_sub(word.len())..=pos {
                let end = start + word.len();
                if self.text.get(start..end) != Some(word) {
                    continue;
                }
                if word.as_bytes()[0].is_ascii_alphabetic() {
                    let ident = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
                    if self.text.as_bytes()[..start].last().is_some_and(ident)
                        || self.text.as_bytes().get(end).is_some_and(ident)
                    {
                        continue;
                    }
                }
                return Some(
                    json!({"contents": {"kind": "plaintext", "value": info}, "range": self.range(start..end)}),
                );
            }
        }
        None
    }

    fn completions(&self) -> Value {
        let mut entries: Vec<Value> = KEYWORDS
            .iter()
            .map(|(word, info)| json!({"label": word, "kind": 14, "documentation": info}))
            .collect();
        for sym in &self.symbols {
            if sym.kind == SymbolKind::Test {
                continue;
            }
            entries.push(json!({"label": sym.name, "kind": if sym.kind == SymbolKind::Function { 3 } else { 7 }}));
            entries.extend(
                sym.children
                    .iter()
                    .map(|method| json!({"label":method.name,"kind":2,"detail":sym.name})),
            );
        }
        json!(entries)
    }
}

fn read(reader: &mut impl BufRead) -> Result<Option<Value>> {
    let mut size: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("Content-Length")
        {
            size = Some(value.trim().parse()?);
        }
    }
    let n = size.context("missing LSP Content-Length")?;
    ensure!(n <= 16 * 1024 * 1024, "LSP message exceeds 16 MiB");
    let mut data = vec![0; n];
    reader.read_exact(&mut data)?;
    Ok(Some(serde_json::from_slice(&data)?))
}

fn write(writer: &mut impl Write, value: Value) -> Result<()> {
    let data = serde_json::to_vec(&value)?;
    write!(writer, "Content-Length: {}\r\n\r\n", data.len())?;
    writer.write_all(&data)?;
    writer.flush()?;
    Ok(())
}

type Documents = BTreeMap<String, Arc<Document>>;
type Output<W> = Arc<Mutex<(u64, W)>>;

#[derive(clap::Args)]
pub struct Options {
    /// Use editor features without spawning the Blood compiler
    #[arg(long)]
    syntax_only: bool,
    /// Delay type checking until typing pauses for this many milliseconds
    #[arg(long, default_value_t = 180)]
    debounce: u64,
}

fn publish(writer: &mut impl Write, uri: &str, version: &Value, diagnostics: Value) -> Result<()> {
    let mut params = json!({"uri":uri,"diagnostics":diagnostics});
    if version.is_number() {
        params["version"] = version.clone();
    }
    write(
        writer,
        json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":params}),
    )
}

fn changed(doc: Option<&Document>, changes: &Value) -> Option<String> {
    let mut text = doc.map(|d| d.text.clone());
    for change in changes.as_array()? {
        let replacement = change["text"].as_str()?;
        if change["range"].is_object() {
            let d = Document::new(text.take()?);
            let start = d.offset(&change["range"]["start"])?;
            let end = d.offset(&change["range"]["end"])?;
            if start > end {
                return None;
            }
            let mut next = d.text;
            next.replace_range(start..end, replacement);
            text = Some(next);
        } else {
            text = Some(replacement.to_owned());
        }
    }
    text
}

fn serve<W: Write + Send>(
    reader: impl BufRead,
    writer: W,
    compiler: Option<PathBuf>,
    delay: Duration,
) -> Result<u8> {
    let output = Arc::new(Mutex::new((0, writer)));
    thread::scope(|scope| {
        let (tx, rx) = mpsc::channel();
        let worker = compiler.map(|compiler| {
            let writer = output.clone();
            scope.spawn(move || check::worker(rx, writer, compiler, delay))
        });
        let result = protocol(reader, &output, worker.is_some().then_some(&tx));
        drop(tx);
        if let Some(handle) = worker {
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("type checker stopped unexpectedly"))??;
        }
        result
    })
}

fn protocol<W: Write>(
    mut reader: impl BufRead,
    writer: &Output<W>,
    checks: Option<&mpsc::Sender<check::Snapshot>>,
) -> Result<u8> {
    let mut docs = Documents::new();
    let mut shutdown = false;
    let send = |msg| write(&mut writer.lock().unwrap().1, msg);
    while let Some(msg) = read(&mut reader)? {
        let params = &msg["params"];
        let doc = &params["textDocument"];
        let uri = doc["uri"].as_str().unwrap_or_default();
        let id = &msg["id"];
        let method = msg["method"].as_str().unwrap_or_default();
        let error = |code: i32, message: &str| {
            send(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
        };
        if method == "exit" {
            return Ok(u8::from(!shutdown));
        }
        if shutdown {
            if !id.is_null() {
                error(-32600, "Server shut down")?;
            }
            continue;
        }
        let result = match method {
            "initialize" => json!({
                "capabilities":{
                    "positionEncoding":"utf-16",
                    "textDocumentSync":{"openClose":true,"change":2,"save":true},
                    "documentSymbolProvider":true,
                    "definitionProvider":true,
                    "referencesProvider":true,
                    "renameProvider":{"prepareProvider":true},
                    "documentFormattingProvider":true,
                    "hoverProvider":true,
                    "completionProvider":{"triggerCharacters":["."]}
                },
                "serverInfo":{"name":"bloodpp","version":env!("CARGO_PKG_VERSION")}
            }),
            "shutdown" => {
                shutdown = true;
                writer.lock().unwrap().0 += 1;
                Value::Null
            }
            "textDocument/didOpen"
            | "textDocument/didChange"
            | "textDocument/didClose"
            | "textDocument/didSave"
            | "workspace/didChangeWatchedFiles" => {
                if uri.is_empty() && method != "workspace/didChangeWatchedFiles" {
                    continue;
                }
                let mut immediate = None;
                match method {
                    "textDocument/didClose" => {
                        docs.remove(uri);
                        immediate = Some(json!([]));
                    }
                    "textDocument/didSave" | "workspace/didChangeWatchedFiles" => {}
                    _ => {
                        let text = if method == "textDocument/didOpen" {
                            doc["text"].as_str().map(str::to_owned)
                        } else {
                            if let Some(old) = docs.get(uri).and_then(|d| d.version.as_i64())
                                && doc["version"].as_i64().is_some_and(|next| next <= old)
                            {
                                continue;
                            }
                            changed(docs.get(uri).map(Arc::as_ref), &params["contentChanges"])
                        };
                        let Some(text) = text else {
                            continue;
                        };
                        let mut document = Document::new(text);
                        document.version = doc["version"].clone();
                        if checks.is_none() || document.translation.is_err() {
                            immediate = Some(document.diagnostics());
                        }
                        docs.insert(uri.to_owned(), Arc::new(document));
                    }
                }
                let epoch = {
                    let mut out = writer.lock().unwrap();
                    out.0 += 1;
                    if let Some(errors) = immediate {
                        publish(&mut out.1, uri, &doc["version"], errors)?;
                    }
                    out.0
                };
                if let Some(tx) = checks {
                    tx.send((epoch, docs.clone()))
                        .context("type checker disconnected")?;
                }
                continue;
            }
            "textDocument/documentSymbol" => docs.get(uri).map_or(json!([]), |d| {
                Value::Array(d.symbols.iter().map(|s| d.symbol(s)).collect())
            }),
            "textDocument/hover" => docs
                .get(uri)
                .and_then(|d| d.hover(&params["position"]))
                .unwrap_or(Value::Null),
            "textDocument/completion" => docs.get(uri).map_or(json!([]), |d| d.completions()),
            "textDocument/definition"
            | "textDocument/references"
            | "textDocument/prepareRename"
            | "textDocument/rename" => match workspace::navigate(method, uri, params, &docs) {
                Ok(value) => value,
                Err(message) => {
                    error(-32602, &message)?;
                    continue;
                }
            },
            "textDocument/formatting" => {
                if let Some(d) = docs.get(uri) {
                    match bloodpp::format_source(&d.text) {
                        Ok(text) if text != d.text => {
                            json!([{"range":d.range(0..d.text.len()),"newText":text}])
                        }
                        Ok(_) => json!([]),
                        Err(e) => {
                            error(-32602, &e.message)?;
                            continue;
                        }
                    }
                } else {
                    json!([])
                }
            }
            "bloodpp/emit" => docs
                .get(uri)
                .and_then(|d| d.translation.as_ref().ok())
                .map_or(Value::Null, |g| Value::String(g.text.clone())),
            _ => {
                if !id.is_null() {
                    error(-32601, "Method not found")?;
                }
                continue;
            }
        };
        if !id.is_null() {
            send(json!({"jsonrpc":"2.0","id":id,"result":result}))?;
        }
    }
    Ok(0)
}

pub fn run(compiler: PathBuf, opts: Options) -> Result<u8> {
    serve(
        io::stdin().lock(),
        io::stdout(),
        (!opts.syntax_only).then_some(compiler),
        Duration::from_millis(opts.debounce),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn positions_account_for_supplementary_characters() {
        let doc = Document::new("// 🌙\r\nclass Meter(x: u64);".into());
        assert_eq!(doc.position(7), json!({"line":0,"character":5}));
        assert_eq!(doc.offset(&json!({"line":0,"character":4})), None);
        assert_eq!(doc.offset(&doc.position(9)), Some(9));
        assert!(doc.hover(&json!({"line":1,"character":2})).is_some());
    }

    #[test]
    fn full_document_lifecycle() {
        let mut input = Vec::new();
        let descriptor = json!({"uri":"file:///demo.bpp","version":2});
        for data in [
            json!({"id":1,"method":"initialize"}),
            json!({"method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///demo.bpp","version":1,"text":"/* 🌙 */ class C {"}}}),
            json!({"method":"textDocument/didChange","params":{"textDocument":descriptor,"contentChanges":[{"text":"class C(a: u64) { fn get() -> u64 => this.a }"}]}}),
            json!({"id":2,"method":"textDocument/documentSymbol","params":{"textDocument":descriptor}}),
            json!({"id":3,"method":"bloodpp/emit","params":{"textDocument":descriptor}}),
            json!({"id":4,"method":"textDocument/completion","params":{"textDocument":descriptor}}),
            json!({"method":"textDocument/didClose","params":{"textDocument":descriptor}}),
            json!({"id":5,"method":"unknown"}),
            json!({"id":6,"method":"shutdown"}),
            json!({"method":"exit"}),
        ] {
            write(&mut input, data).unwrap();
        }
        let mut output = Vec::new();
        assert_eq!(
            serve(Cursor::new(input), &mut output, None, Duration::ZERO).unwrap(),
            0
        );
        let mut response = Cursor::new(output);
        let mut r = Vec::new();
        while let Some(msg) = read(&mut response).unwrap() {
            r.push(msg);
        }
        assert_eq!(r.len(), 9);
        assert_eq!(r[0]["result"]["capabilities"]["positionEncoding"], "utf-16");
        assert_eq!(r[1]["params"]["diagnostics"][0]["code"], "BPP004");
        assert_eq!(
            r[1]["params"]["diagnostics"][0]["range"]["start"]["character"],
            17
        );
        assert_eq!(r[2]["params"]["diagnostics"], json!([]));
        assert_eq!(r[3]["result"][0]["children"][0]["name"], "get");
        assert!(
            r[4]["result"]
                .as_str()
                .unwrap()
                .contains("fn C.get(this: C)")
        );
        assert!(
            r[5]["result"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["label"] == "get")
        );
        assert_eq!(r[6]["params"]["diagnostics"], json!([]));
        assert_eq!(r[7]["error"]["code"], -32601);
        assert_eq!(r[8]["result"], Value::Null);
    }
}
