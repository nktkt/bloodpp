use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_bloodpp"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn both(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn success(dir: &Path, args: &[&str]) -> String {
    let output = cli(dir, args);
    assert!(
        output.status.success(),
        "{args:?} failed: {}",
        both(&output)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn failure(dir: &Path, args: &[&str]) -> String {
    let output = cli(dir, args);
    assert!(!output.status.success(), "{args:?} unexpectedly succeeded");
    let text = both(&output);
    assert!(!text.contains("panicked"), "{text}");
    text
}

#[test]
fn cli_and_subcommands_have_consistent_help() {
    for cmd in [
        "run", "build", "test", "emit", "check", "lint", "new", "doctor", "lsp", "clean", "fmt",
        "watch", "pkg", "repl",
    ] {
        assert!(success(Path::new("."), &[cmd, "--help"]).contains("Usage:"));
    }
    assert!(success(Path::new("."), &["--version"]).contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn new_projects_are_not_overwritten() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    success(dir, &["new", "test-app"]);
    let path = dir.join("test-app/main.bpp");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .starts_with("namespace test_app")
    );
    fs::write(&path, "important").unwrap();
    assert!(failure(dir, &["new", "test-app"]).contains("overwrite"));
    assert_eq!(fs::read_to_string(path).unwrap(), "important");
    assert!(failure(dir, &["new", "123"]).contains("--name"));
    success(dir, &["new", "other dir", "--name", "kit", "--lib"]);
    assert!(dir.join("other dir/lib.bpp").is_file());
    assert!(
        !fs::read_to_string(dir.join("other dir/package.blood"))
            .unwrap()
            .contains("entry:")
    );
}

#[test]
fn stdin_needs_no_compiler() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_bloodpp"))
        .args(["--blood", "/path/that/is/missing", "emit", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"fn f() -> u64 => 42")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"fn f() -> u64 { 42 }");
}

#[test]
fn emit_nested_projects_preserves_plain_blood_and_ignores_caches() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    success(dir, &["new", "demo"]);
    for d in ["demo/target", "demo/.blood", "demo/src"] {
        fs::create_dir(dir.join(d)).unwrap();
    }
    fs::write(dir.join("demo/target/broken.bpp"), "{").unwrap();
    fs::write(dir.join("demo/.blood/broken.bpp"), "{").unwrap();
    fs::write(dir.join("demo/src/lib.bloodpp"), "class Point(x: i64);").unwrap();
    let original = b"// class X\r\nfn class() {}\r\n";
    fs::write(dir.join("demo/src/plain.blood"), original).unwrap();
    success(dir, &["emit", "demo", "-o", "out"]);
    assert_eq!(fs::read(dir.join("out/src/plain.blood")).unwrap(), original);
    assert!(
        fs::read_to_string(dir.join("out/src/lib.blood"))
            .unwrap()
            .contains("Point.new")
    );
    assert!(!dir.join("out/.blood").exists());
    assert!(!dir.join("out/target").exists());
    assert!(!dir.join("demo/main.blood").exists());
    assert!(failure(dir, &["emit", "demo", "-o", "out"]).contains("overwrite"));
    fs::write(dir.join("demo/src/lib.bpp"), "fn helper() {}").unwrap();
    assert!(failure(dir, &["emit", "demo", "-o", "copy"]).contains("multiple files"));
    assert!(!dir.join("copy").exists());
}

#[test]
fn emit_file_and_map_are_distinct() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let src = "fn f(n: i64) -> i64 => n |> echo\n";
    fs::write(dir.join("my file.bpp"), src).unwrap();
    success(
        dir,
        &["emit", "my file.bpp", "-o", "out.blood", "--map", "out.map"],
    );
    let map: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("out.map")).unwrap()).unwrap();
    assert_eq!(map["source"], "my file.bpp");
    assert!(map["segments"].as_array().unwrap().len() > 3);
    assert_eq!(
        fs::read_to_string(dir.join("out.blood")).unwrap(),
        "fn f(n: i64) -> i64 { echo(n) }\n"
    );
    for paths in [["-o", "my file.bpp"], ["--map", "my file.bpp"]] {
        assert!(failure(dir, &["emit", "my file.bpp", paths[0], paths[1]]).contains("must differ"));
    }
    assert_eq!(fs::read_to_string(dir.join("my file.bpp")).unwrap(), src);
}

#[test]
fn frontend_errors_prevent_backend_invocation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("bad.bpp"), "fn example() {\n    x |> foo(_, _)\n}").unwrap();
    let text = failure(dir, &["--blood", "./absent", "check", "bad.bpp"]);
    assert!(text.contains("bad.bpp:2:17: error[BPP302]"), "{text}");
    fs::write(dir.join("bad.bpp"), "pub fn main() {}").unwrap();
    assert!(failure(dir, &["--blood", "./absent", "check", "bad.bpp"]).contains("cannot start"));
}

#[test]
#[ignore = "requires Blood 0.0.19 and native tools"]
fn new_check_lint_test_run_and_build() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    success(dir, &["doctor"]);
    success(dir, &["new", "demo"]);
    let demo = dir.join("demo");
    let before = fs::read(demo.join("main.bpp")).unwrap();
    success(&demo, &["check"]);
    success(&demo, &["lint"]);
    assert!(success(&demo, &["test", "-k", "ticks"]).contains("passed=1"));
    let expected = "Hello, Blood++! count = 3\n";
    assert_eq!(success(&demo, &["run"]), expected);
    success(&demo, &["build", "--release", "-o", "output/demo app"]);
    let binary = Command::new(demo.join("output/demo app")).output().unwrap();
    assert!(binary.status.success());
    assert_eq!(binary.stdout, expected.as_bytes());
    assert_eq!(fs::read(demo.join("main.bpp")).unwrap(), before);
    assert!(!demo.join("main.blood").exists());
    assert!(!demo.join(".blood").exists());
    success(dir, &["new", "kit", "--lib"]);
    success(dir, &["test", "kit"]);
}

#[test]
#[ignore = "requires Blood 0.0.19 and native tools"]
fn arguments_cwd_and_nonzero_exit_status() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("marker"), "here").unwrap();
    fs::write(
        dir.join("prog.bpp"),
        r#"namespace app
pub fn main() -> u8 needs { std.sys.Env, std.sys.Stdio, std.sys.Fs } fails { std.sys.IoError } {
    args := std.os.args()
    word := std.sys.Fs.read_text("marker") ?? "missing"
    std.sys.Stdio.write_out("${args[0]}:${args[1]}:$word")?
    17
}"#,
    )
    .unwrap();
    let output = cli(dir, &["run", "prog.bpp", "--", "--flag", "a ; b"]);
    assert_eq!(output.status.code(), Some(17), "{}", both(&output));
    assert_eq!(output.stdout, b"--flag:a ; b:here");
}

#[test]
#[ignore = "requires Blood 0.0.19"]
fn original_locations_for_type_and_ownership_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("sample.bpp"), "namespace app\nclass Pair(x:i64, y:i64) {\n    pub fn sum() -> u64 => \"日本語\"\n}\npub fn main() { let _ = Pair.new(1,2).sum() }\n").unwrap();
    let error = failure(dir, &["check", "sample.bpp"]);
    assert!(error.contains("type_mismatch"), "{error}");
    assert!(error.contains("sample.bpp:3:28"), "{error}");
    assert!(
        error.contains("3 |     pub fn sum() -> u64 => \"日本語\""),
        "{error}"
    );
    assert!(!error.contains("main.blood:"), "{error}");
    fs::write(dir.join("sample.bpp"), "namespace app\nclass Buffer(text:str) {\n    pub move fn close() -> str => move this.text\n}\npub fn main() {\n    b := Buffer.new(\"test\")\n    let _ = b.close()\n    let _ = b.close()\n}").unwrap();
    let error = failure(dir, &["check", "sample.bpp"]);
    assert!(error.contains("use_after_move"), "{error}");
    for location in ["sample.bpp:7:13", "sample.bpp:8:13"] {
        assert!(error.contains(location), "{error}");
    }
}

#[test]
#[ignore = "requires Blood 0.0.19 and native tools"]
fn all_examples_typecheck_and_pass_their_tests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for source in [
        "examples/hello.bpp",
        "examples/generics.bloodpp",
        "examples/pipeline.bpp",
        "examples/settings.bpp",
        "examples/ledger",
        "examples/geometry",
    ] {
        success(root, &["check", source]);
        success(root, &["test", source]);
    }
    assert_eq!(
        success(root, &["run", "examples/pipeline.bpp", "--", " 12 "]),
        "720 seconds\n"
    );
    assert_eq!(
        success(root, &["run", "examples/ledger"]),
        "Balance: USD 1.53\n"
    );
}

#[test]
fn a_build_target_cannot_be_an_input_source() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    success(dir, &["new", "app"]);
    let before = fs::read(dir.join("app/main.bpp")).unwrap();
    let error = failure(dir, &["build", "app", "-o", "app/main.bpp"]);
    assert!(error.contains("must differ"), "{error}");
    assert_eq!(fs::read(dir.join("app/main.bpp")).unwrap(), before);
}

#[test]
#[ignore = "requires Blood 0.0.19 and native tools"]
fn workspace_members_and_local_dependencies() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for folder in ["lib", "app"] {
        fs::create_dir(dir.join(folder)).unwrap();
    }
    for (name, contents) in [
        (
            "workspace.blood",
            r#"Workspace { members: ["lib", "app"] }"#,
        ),
        ("lib/package.blood", r#"Package { name: "calc" }"#),
        (
            "lib/math.bpp",
            "namespace calc\n@derive(Copy)\npub class Number(value: i64) {\n    pub fn double() -> i64 => this.value * 2\n}\n",
        ),
        (
            "app/package.blood",
            r#"Package {
    name: "entry"
    deps: [Dep { name: "calc", source: .Path { path: "../lib" } }]
    entry: "entry.main"
}"#,
        ),
        (
            "app/main.bpp",
            r#"namespace entry
pub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {
    n := new calc.Number(21)
    std.sys.Stdio.write_out("${n.double()}\n")?
}
test "sibling package" {
    n := new calc.Number(5)
    assert n.double() == 10
}"#,
        ),
    ] {
        fs::write(dir.join(name), contents).unwrap();
    }
    success(dir, &["check"]);
    assert_eq!(success(dir, &["run", "--entry", "entry.main"]), "42\n");
    success(dir, &["test"]);
    assert!(!dir.join("lib/math.blood").exists());
}

#[test]
#[ignore = "requires Blood 0.0.19 and native tools"]
fn guards_postfix_and_nonfirst_pipeline_slots() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(
        dir.join("proof.bpp"),
        r#"namespace proof

fn some_or_zero(input: Option<i64>) -> i64 {
    guard let .Some(value) = input else { return 0 }
    value
}
fn plus_one(n: i64) -> i64 => n + 1
fn increment(mut n: i64) { n++ }
fn subtract(a: i64, b: i64) -> i64 => a - b

test "pipeline with a mutable argument" {
    val := 3i64
    val |> increment(mut _)
    val--
    assert (val |> plus_one) == 4
    assert (val |> subtract(10, _)) == 7
    assert some_or_zero(.Some(3)) == 3
    assert some_or_zero(.None) == 0
}"#,
    )
    .unwrap();
    success(dir, &["test", "proof.bpp"]);
}
