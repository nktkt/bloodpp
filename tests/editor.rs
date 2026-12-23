use bloodpp::navigation::Navigation;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

fn rename(text: &str, at: usize, name: &str) -> String {
    let mut index = Navigation::default();
    index.add("doc", text).unwrap();
    let edits = index
        .rename("doc", at, name)
        .unwrap_or_else(|e| panic!("{text} at {at}: {e}"));
    let mut result = text.to_owned();
    for site in edits.into_iter().rev() {
        result.replace_range(site.span, name);
    }
    result
}

#[test]
fn rename_tracks_interpolations_and_shadowing_but_not_literals_or_fields() {
    let text = r####"fn f(value: u64, other: u64) {
    let x = value
    // value
    /* value */
    if value > 0 {
        value := value + 1
        assert value > 1
    }
    report("value=$value, ${value + x}, $$value")
    report(r#"$value"#)
    report(b"$value")
    assert object.value == value
}
fn g(value: u64) -> u64 => value
"####;
    let result = rename(text, text.find("x = value").unwrap() + 5, "amount");
    assert_eq!(
        result,
        r####"fn f(amount: u64, other: u64) {
    let x = amount
    // value
    /* value */
    if amount > 0 {
        value := amount + 1
        assert value > 1
    }
    report("value=$amount, ${amount + x}, $$value")
    report(r#"$value"#)
    report(b"$value")
    assert object.value == amount
}
fn g(value: u64) -> u64 => value
"####
    );
    let mut index = Navigation::default();
    index.add("doc", text).unwrap();
    for conflict in [
        "x",
        "other",
        "fn",
        "class",
        "_",
        "2bad",
        "two words",
        "return",
        "",
    ] {
        assert!(
            index
                .rename("doc", text.find("value").unwrap(), conflict)
                .is_err()
        );
    }
    assert_eq!(
        index.rename_span("doc", text.find("// value").unwrap() + 4),
        None
    );
    let pos = text.find("value := ").unwrap();
    assert_eq!(
        index
            .definition("doc", text.find("assert value").unwrap() + 8)
            .unwrap()
            .span
            .start,
        pos
    );
}

#[test]
fn patterns_loops_and_closures_have_their_own_bindings() {
    for (text, want) in [
        (
            "fn f() { repeat 3 as i { print(i) }; print(i) }",
            "fn f() { repeat 3 as z { print(z) }; print(i) }",
        ),
        (
            "fn f() { for i in xs { print(i) }; print(i) }",
            "fn f() { for z in xs { print(z) }; print(i) }",
        ),
        (
            "fn f() { guard let .Some(i) = x else { return }; print(i) }",
            "fn f() { guard let .Some(z) = x else { return }; print(z) }",
        ),
        (
            "fn f() { if x is .Some(i) { print(i) }; print(i) }",
            "fn f() { if x is .Some(z) { print(z) }; print(i) }",
        ),
        (
            "fn f() { match x { .Some(i) if i > 0 => i, _ => i } }",
            "fn f() { match x { .Some(z) if z > 0 => z, _ => i } }",
        ),
        (
            "fn f() { xs.filter { i => i > 0 }; print(i) }",
            "fn f() { xs.filter { z => z > 0 }; print(i) }",
        ),
        (
            "fn f() { map { (i: u64) -> u64 => i }; print(i) }",
            "fn f() { map { (z: u64) -> u64 => z }; print(i) }",
        ),
        (
            "fn f(i: u64) -> u64 => i + i\nfn g(i: u64) -> u64 => i",
            "fn f(z: u64) -> u64 => z + z\nfn g(i: u64) -> u64 => i",
        ),
    ] {
        let definition = text
            .bytes()
            .zip(want.bytes())
            .position(|(a, b)| a != b)
            .unwrap();
        assert_eq!(rename(text, definition, "z"), want);
    }
}

#[test]
fn method_navigation_uses_receiver_and_namespace_hints() {
    let defs = "namespace sample\nclass First(n:u64) { fn read() -> u64 => this.n }\nclass Second(n:u64) { fn read() -> u64 => this.n }";
    let calls = "namespace sample\nfn f(a: First) { b := new Second(1); a.read(); b.read() }";
    let mut index = Navigation::default();
    index.add("lib", defs).unwrap();
    index.add("main", calls).unwrap();
    let first = index
        .definition("main", calls.find("read").unwrap())
        .unwrap();
    assert_eq!(first.uri, "lib");
    assert_eq!(first.span.start, defs.find("read").unwrap());
    assert_eq!(
        index
            .definition("main", calls.rfind("read").unwrap())
            .unwrap()
            .span
            .start,
        defs.rfind("read").unwrap()
    );
    assert_eq!(
        index
            .definition("lib", defs.rfind(".n").unwrap() + 1)
            .unwrap()
            .span
            .start,
        defs.rfind("n:u64").unwrap()
    );
    assert_eq!(index.references("lib", first.span.start, false).len(), 1);
}

struct Client {
    child: Child,
    messages: mpsc::Receiver<Value>,
    saved: Vec<Value>,
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Client {
    fn start(opts: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bloodpp"))
            .arg("lsp")
            .args(opts)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = BufReader::new(child.stdout.take().unwrap());
        let (sender, messages) = mpsc::channel();
        thread::spawn(move || {
            loop {
                let mut line = String::new();
                if input.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let length = line
                    .strip_prefix("Content-Length: ")
                    .unwrap()
                    .trim()
                    .parse::<usize>()
                    .unwrap();
                line.clear();
                input.read_line(&mut line).unwrap();
                let mut data = vec![0; length];
                input.read_exact(&mut data).unwrap();
                if sender.send(serde_json::from_slice(&data).unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            messages,
            saved: vec![],
        };
        let init = client.request(1, "initialize", json!({"capabilities":{}}));
        assert_eq!(
            init["result"]["capabilities"]["renameProvider"]["prepareProvider"],
            true
        );
        assert_eq!(
            init["result"]["capabilities"]["textDocumentSync"]["change"],
            2
        );
        client.notify("initialized", json!({}));
        client
    }

    fn send(&mut self, msg: Value) {
        let bytes = serde_json::to_vec(&msg).unwrap();
        let stdin = self.child.stdin.as_mut().unwrap();
        write!(stdin, "Content-Length: {}\r\n\r\n", bytes.len()).unwrap();
        stdin.write_all(&bytes).unwrap();
        stdin.flush().unwrap();
    }
    fn take(&mut self, predicate: impl Fn(&Value) -> bool) -> Value {
        if let Some(pos) = self.saved.iter().position(&predicate) {
            return self.saved.remove(pos);
        }
        loop {
            let msg = self
                .messages
                .recv_timeout(Duration::from_secs(30))
                .unwrap_or_else(|e| panic!("{e}, got {:?}", self.saved));
            if predicate(&msg) {
                return msg;
            }
            self.saved.push(msg);
        }
    }
    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params}));
    }
    fn request(&mut self, id: usize, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        self.take(|msg| msg["id"] == id)
    }
    fn open(&mut self, uri: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument":{"uri":uri,"languageId":"bloodpp","version":1,"text":text}}),
        );
    }
    fn diagnostics(&mut self, uri: &str, version: i64) -> Value {
        self.take(|msg| {
            msg["method"] == "textDocument/publishDiagnostics"
                && msg["params"]["uri"] == uri
                && msg["params"]["version"] == version
        })["params"]["diagnostics"]
            .clone()
    }
    fn shutdown(&mut self) {
        self.request(999, "shutdown", Value::Null);
        self.notify("exit", Value::Null);
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn protocol_navigates_closed_siblings_formats_and_renames_unsaved_text() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().canonicalize().unwrap();
    fs::write(dir.join("package.blood"), r#"Package {name: "sample"}"#).unwrap();
    fs::write(
        dir.join("lib file.bloodpp"),
        "namespace sample\npub fn twice(n: u64) -> u64 => n * 2\n",
    )
    .unwrap();
    let uri = format!("file://{}/main.bpp", dir.display());
    let text = "namespace sample\nfn launch(){ x:=twice(2); print(x) }";
    let mut c = Client::start(&["--syntax-only"]);
    c.open(&uri, text);
    assert_eq!(c.diagnostics(&uri, 1), json!([]));
    let pos = |column: usize| json!({"textDocument":{"uri":uri},"position":{"line":1,"character":column}});
    let def = c.request(2, "textDocument/definition", pos(17));
    assert!(
        def["result"]["uri"]
            .as_str()
            .unwrap()
            .ends_with("lib%20file.bloodpp"),
        "{def}"
    );
    assert_eq!(def["result"]["range"]["start"]["character"], 7);
    let col = text.lines().nth(1).unwrap().rfind('x').unwrap();
    let prep = c.request(3, "textDocument/prepareRename", pos(col));
    assert_eq!(prep["result"]["placeholder"], "x");
    let mut rename = pos(col);
    rename["newName"] = json!("count");
    let result = c.request(4, "textDocument/rename", rename.clone());
    assert_eq!(
        result["result"]["changes"][&uri].as_array().unwrap().len(),
        2
    );
    rename["newName"] = json!("let");
    assert_eq!(
        c.request(5, "textDocument/rename", rename)["error"]["code"],
        -32602
    );
    let format = c.request(
        6,
        "textDocument/formatting",
        json!({"textDocument":{"uri":uri}}),
    );
    assert!(
        format["result"][0]["newText"]
            .as_str()
            .unwrap()
            .contains("    x := twice(2);")
    );
    let refs = c.request(7, "textDocument/references", pos(col));
    assert_eq!(refs["result"].as_array().unwrap().len(), 2);
    c.shutdown();
}

#[test]
#[ignore = "requires Blood 0.0.19"]
fn background_type_checks_map_utf16_and_respect_unsaved_dependencies() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().canonicalize().unwrap();
    fs::write(dir.join("package.blood"), r#"Package { name: "sample" }"#).unwrap();
    fs::write(
        dir.join("other.bpp"),
        "namespace sample\npub fn value() -> str => \"hello\"\n",
    )
    .unwrap();
    let uri = format!("file://{}/main.bpp", dir.display());
    let other = format!("file://{}/other.bpp", dir.display());
    let mut c = Client::start(&["--debounce", "60"]);
    let line = "pub fn main() { emoji := \"🌙\"; let x: u64 = value() }";
    c.open(&uri, &format!("namespace sample\n{line}"));
    let errors = c.diagnostics(&uri, 1);
    assert_eq!(errors[0]["code"], "type_mismatch", "{errors}");
    assert_eq!(
        errors[0]["range"]["start"],
        json!({"line":1,"character":line[..line.find("value").unwrap()].encode_utf16().count()})
    );
    c.open(&other, "namespace sample\npub fn value() -> u64 => 42\n");
    assert_eq!(c.diagnostics(&uri, 1), json!([]));
    assert_eq!(c.diagnostics(&other, 1), json!([]));
    for (v, replacement) in [(2, "missing"), (3, "value")] {
        let column = line[..line.find("value").unwrap()].encode_utf16().count();
        c.notify("textDocument/didChange",json!({"textDocument":{"uri":uri,"version":v},
            "contentChanges":[{"range":{"start":{"line":1,"character":column},"end":{"line":1,"character":column+if v==2{5}else{7}}},"text":replacement}]}));
    }
    assert_eq!(c.diagnostics(&uri, 3), json!([]));
    assert!(!c.saved.iter().any(|m| m["params"]["version"] == 2));
    c.notify(
        "textDocument/didClose",
        json!({"textDocument":{"uri":other}}),
    );
    assert_eq!(c.diagnostics(&uri, 3)[0]["code"], "type_mismatch");
    c.shutdown();
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    assert!(
        fs::read_to_string(dir.join("other.bpp"))
            .unwrap()
            .contains("\"hello\"")
    );
}
