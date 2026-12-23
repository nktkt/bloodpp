use bloodpp::{Fragment, default_numbers, format_source, fragment};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn run(dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_bloodpp"))
        .current_dir(dir)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn formatting_uses_the_lexer_and_is_stable() {
    let before = "namespace sample\npub class Counter<T>(v:T){\n  pub fn get()->T=>this.v\n}\nfn main(){x:=new Counter<i64>(-1);guard x.get()<0 else{return};x.get()|>.show()}";
    let after = r#"namespace sample
pub class Counter<T>(v: T) {
    pub fn get() -> T => this.v
}
fn main() {
    x := new Counter<i64>(-1);
    guard x.get() < 0 else { return };
    x.get() |> .show()
}
"#;
    assert_eq!(format_source(before).unwrap(), after);
    assert_eq!(format_source(after).unwrap(), after);
    let tricky = r####"// {}
fn f(){
 x:=r#"{ $$x   " //hello
     exact"}"#
/* A /* { */ B */
y:="literal   ${ x } { // }"  // }
z:=b"escaped \" }"
foo();.Some(x)
}
"####;
    let result = format_source(tricky).unwrap();
    assert!(result.contains("    /* A /* { */ B */"));
    assert!(result.contains(
        r###"r#"{ $$x   " //hello
     exact"}"#"###
    ));
    assert!(result.contains(r#""literal   ${ x } { // }" // }"#));
    assert!(result.contains("foo();\n    .Some(x)"));
    assert_eq!(format_source(&result).unwrap(), result);
    assert_eq!(
        format_source("x:=true\r\n\r\n\r\n y:=false").unwrap(),
        "x := true\r\n\r\ny := false\r\n"
    );
    assert_eq!(format_source("  \t\n").unwrap(), "");
    assert!(format_source("fn bad( {").is_err());
}

#[test]
fn check_stdin_and_directory_writes_are_safe() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let source = "fn f()->u64=>42";
    let formatted = "fn f() -> u64 => 42\n";
    let file = dir.join("a.bpp");
    fs::write(&file, source).unwrap();
    fs::write(dir.join("z.bloodpp"), "fn broken() {").unwrap();
    fs::write(dir.join("normal.blood"), "untouched").unwrap();
    fs::create_dir(dir.join("target")).unwrap();
    fs::write(dir.join("target/skip.bpp"), "(").unwrap();
    let out = run(dir, &["fmt"], "");
    assert!(!out.status.success());
    assert_eq!(fs::read_to_string(&file).unwrap(), source);
    fs::write(dir.join("z.bloodpp"), source).unwrap();
    assert_eq!(run(dir, &["fmt", "--check"], "").status.code(), Some(1));
    assert_eq!(
        run(dir, &["fmt", "--stdout", "a.bpp"], "").stdout,
        formatted.as_bytes()
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), source);
    assert!(run(dir, &["fmt", ".", "a.bpp"], "").status.success());
    assert_eq!(fs::read_to_string(&file).unwrap(), formatted);
    assert_eq!(
        fs::read_to_string(dir.join("normal.blood")).unwrap(),
        "untouched"
    );
    assert!(run(dir, &["fmt", "--check"], "").status.success());
    assert_eq!(run(dir, &["fmt", "-"], source).stdout, formatted.as_bytes());
    assert!(!run(dir, &["fmt", "-", "--check"], source).status.success());
}

#[test]
fn the_repl_recognizes_complete_entries_without_rewriting_literals() {
    assert_eq!(fragment("fn x() { // }").unwrap(), Fragment::More);
    assert_eq!(fragment("@derive(Copy)").unwrap(), Fragment::More);
    assert_eq!(fragment("x |> ").unwrap(), Fragment::More);
    assert_eq!(
        fragment("fn twice(x: u64) -> u64 => x * 2").unwrap(),
        Fragment::Declaration
    );
    assert_eq!(fragment("x := \"{\"").unwrap(), Fragment::Statement);
    assert_eq!(fragment("(1 + 2) |> inc").unwrap(), Fragment::Expression);
    assert_eq!(
        default_numbers("f(12, 3.1, -7, 8i32, v.0, \"30\") // 2").unwrap(),
        "f(12u64, 3.1f64, -7i64, 8i32, v.0, \"30\") // 2"
    );
}

#[test]
#[ignore = "requires Blood 0.0.19 and native tools"]
fn repl_evaluates_real_programs_keeps_mutations_and_recovers() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(
        dir.path(),
        &["repl"],
        r#"fn unfinished() {
:cancel
1 + 2
@derive(Copy)
class Counter(n: u64) {
    pub mut fn tick() { this.n++ }
}
x := new Counter(9)
x.tick()
:type x.n
bad := missing_name()
fn twice(v: u64) -> u64 => v * 2
x.n |> twice
std.sys.Stdio.write_out("once\n")?
x.n
:reset
x.n
:quit
"#,
    );
    assert!(!out.status.success());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.contains("missing_name") && err.contains("unbound_name"),
        "{err}"
    );
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "3\nu64\n20\nonce\n10\n",
        "{err}"
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
#[ignore = "requires Blood 0.0.19 and native tools"]
fn repl_loads_a_file_and_supports_evaluation_without_prompts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = run(
        root,
        &[
            "repl",
            "examples/hello.bpp",
            "-e",
            "x := Counter.new(6)",
            "-e",
            "x.tick()",
            "-e",
            "x.read() |> twice",
            "-e",
            ":type 3.5",
            "-e",
            "-5 + 2",
            "-e",
            "2.5 * 2",
        ],
        "",
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, b"14\nf64\n-3\n5.0\n");
}
