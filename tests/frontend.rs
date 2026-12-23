use bloodpp::{compile, entry_point, line_col};

fn lower(s: &str) -> String {
    let code = compile(s).unwrap_or_else(|e| panic!("{}", e.display("input.bpp", s)));
    // A second pass over generated Blood must not change its meaning.
    assert_eq!(compile(&code.text).unwrap().text, code.text, "{s}");
    code.text
}

#[test]
fn ordinary_blood_is_unchanged() {
    for src in [
        "",
        "namespace app\npub fn main() {}\n",
        "fn f(x: i64) -> i64 { match x { 0 => 1, _ => 2 } }",
        "fn f(x: i64) -> i64 { x--1 }",
        "fn demo() { repeat(1); guard(a) }",
        "fn demo(guard: u64) { f(guard, 1); g(guard); let _ = [guard] }",
        "fn f() { guard[0] = 1; guard += 1; let _ = Record { guard, state } }",
        "quote { $trait_def.spec::<$ty>(mut $spec, $command) }",
        "let valid = new is .Some(v)",
        "for new in values { check(new) }",
        r#""literal $${" "#,
        r#""$${foo |> bar}""#,
        r#""$${unfinished""#,
        "let x = items.map { v => v + 1 }",
        "let r#class = \"repeat 3 { guard c else { a++ } }\"",
        "// ) |> :: /*\nlet x = '\\''\nlet y = b\"{ // a |> b }\"",
        "let s = r##\"a \"# |> b++ /* class C {} */\"##",
        "let s = \"\"\"a |>\nclass /* */ ++\n\"\"\"",
        "fn f() -> i64 needs { X } fails { E } { g()? }",
        "let greater = one >= other && x < 42\n",
    ] {
        assert_eq!(lower(src), src);
    }
}

#[test]
fn raw_strings_and_nested_interpolations() {
    let src = r####"let x = "a |> b ${join("${v |> hex}", "}") |> render} x++"
let y = r#"${a |> b} \" ++"#
let z = "escaped \${4 |> add} \"a++\"""####;
    let code = lower(src);
    assert!(code.contains(r#""a |> b ${render(join("${hex(v)}", "}"))} x++""#));
    assert!(code.contains(r###"r#"${a |> b} \" ++"#"###));
    assert!(code.contains(r#"escaped \${4 |> add} \"a++\""#));
}

#[test]
fn block_comments_can_nest_without_fusing_tokens() {
    let src = "abc/* 日本\n /* » */ || */def\n// /* z\n";
    let text = lower(src);
    assert_eq!(text.len(), src.len());
    assert_eq!(text.lines().count(), src.lines().count());
    assert_eq!(
        text.split_whitespace().collect::<Vec<_>>(),
        ["abc", "def", "//", "/*", "z"]
    );
}

#[test]
fn class_with_generics_and_modes() {
    let result = lower(
        r#"@derive(Copy)
pub class Cache<K: Eq, V>(key: K, priv value: V) {
    pub fn read() -> view V => this.value
    pub mut fn update(move v: V) { this.value = move v }
    pub move fn into() -> V => move this.value
    pub static fn id<X>(move x: X) -> X => move x
}"#,
    );
    for text in [
        "@derive(Copy)\npub struct Cache<K: Eq, V> { key: K, priv value: V }",
        "pub fn Cache.new<K: Eq, V>(move key: K, move value: V) -> Cache<K, V>",
        "pub fn Cache.read<K: Eq, V>(this: Cache<K, V>) -> view V { this.value }",
        "pub fn Cache.update<K: Eq, V>(mut this: Cache<K, V>, move v: V)",
        "pub fn Cache.into<K: Eq, V>(move this: Cache<K, V>)",
        "pub fn Cache.id<K: Eq, V, X>(move x: X) -> X",
    ] {
        assert!(result.contains(text), "missing {text}\n{result}");
    }
}

#[test]
fn class_body_defaults_and_factory() {
    let result = lower(
        r#"class Person {
        name: str = "guest"
        age: u32 = 18
        static fn new(n: str) -> Self { Self { name: n.clone() } }
        fn clone_name() -> str => "Self: ${this.name}"
    }"#,
    );
    assert_eq!(result.matches("Person.new").count(), 1);
    assert!(result.contains("fn Person.new(n: str) -> Person { Person { name: n.clone() } }"));
    assert!(result.contains("name: str = \"guest\", age: u32 = 18"));
    assert!(result.contains("\"Self: ${this.name}\""));
}

#[test]
fn simple_record_and_extension() {
    let result = lower(
        "pub class Pair<A, B>(a: A, b: B);\nextend Pair<A,B> { pub fn first() -> view A => this.a }",
    );
    assert_eq!(result.matches("struct Pair").count(), 1);
    assert_eq!(result.matches("Pair.new").count(), 1);
    assert!(result.contains("fn Pair.first<A,B>(this: Pair<A, B>)"));
    assert_eq!(
        lower("new other::Pair<i64, Vec<str>>(a, b)"),
        "other.Pair.new<i64, Vec<str>>(a, b)"
    );
}

#[test]
fn generic_self_and_method_annotations() {
    let text = lower(
        "class C<T>(v: T) { @inline pub fn id(other: Self) -> view Self => other\n static fn wrap(move v: T) -> Self => new Self(move v) }",
    );
    assert!(text.contains("@inline pub fn C.id<T>(this: C<T>, other: C<T>) -> view C<T>"));
    assert!(text.contains("fn C.wrap<T>(move v: T) -> C<T> { C.new<T>(move v) }"));
}

#[test]
fn effect_clauses_and_expression_bodies() {
    assert_eq!(
        lower("fn f() -> u32 needs { A } fails { E } => thing()?;\nfn g() => 5"),
        "fn f() -> u32 needs { A } fails { E } { thing()? }\nfn g() { 5 }"
    );
    assert_eq!(
        lower("fn f(a: u64) -> u64 => a\n    |> g\n    |> h(2)\n"),
        "fn f(a: u64) -> u64 { h(g(a), 2) }\n"
    );
}

#[test]
fn statements_nest_and_repeat_has_an_optional_index() {
    let text = lower(
        "fn f() { a := 0u64; repeat 4 as n { guard n > 1 else { continue }; a++ }; repeat 1 { a-- } }",
    );
    assert_eq!(
        text,
        "fn f() { let a = 0u64; for n in 0u64..(4) { if !(n > 1) { continue }; a += 1 }; for _ in 0u64..(1) { a -= 1 } }"
    );
    assert_eq!(
        lower("guard let .Some(v) = x else { return }"),
        "let .Some(v) = x else { return }"
    );
}

#[test]
fn pipe_forms_preserve_call_order_and_evaluate_input_once() {
    for (src, expected) in [
        ("x |> f == y |> g", "f(x) == g(y)"),
        ("x |> f > y |> g", "f(x) > g(y)"),
        ("x |> f && y |> g", "f(x) && g(y)"),
        ("x << 2 |> f", "f(x << 2)"),
        ("a + b |> double", "double(a + b)"),
        ("a |> f() |> g(2)", "g(f(a), 2)"),
        ("a |> f? |> .len()", "(f(a)?).len()"),
        ("next() |> clamp(0, _, 9)", "clamp(0, next(), 9)"),
        ("x |> fill(mut _, 1)", "fill(mut x, 1)"),
        ("x |> take(42, move _)", "take(42, move x)"),
        ("1 |> f(a |> g, _)", "f(g(a), 1)"),
        ("a |> f(_, b |> g)", "f(a, g(b))"),
        (
            "x |> std::num::clamp<i64>(1, 4)",
            "std.num.clamp<i64>(x, 1, 4)",
        ),
        ("let a = f<A,B>(v) |> .get(1)", "let a = (f<A,B>(v)).get(1)"),
        ("return x |> f |> g()", "return g(f(x))"),
        ("[a |> h, b |> f(_, 3)]", "[h(a), f(b, 3)]"),
        ("let x = y\nz |> fun", "let x = y\nfun(z)"),
        ("x |> f\nz |> g", "f(x)\ng(z)"),
        ("v |> f(call(x, y), _)", "f(call(x, y), v)"),
        ("f(x |> h, a |> .g())", "f(h(x), (a).g())"),
        ("x |> f(_, g<A, B>(a, b))", "f(x, g<A, B>(a, b))"),
        ("if x |> ok { return }", "if ok(x) { return }"),
        (
            "match state { .Yes => a |> f, .No => b |> g }",
            "match state { .Yes => f(a), .No => g(b) }",
        ),
    ] {
        assert_eq!(lower(src), expected, "while compiling {src}");
    }
}

#[test]
fn source_offsets_survive_reordering_and_insertions() {
    let src = "/* 日本語 */\r\nclass C(value: str) {\r\n fn f() -> u64 => this.value |> wrong(5, _)\r\n}\r\n";
    let code = compile(src).unwrap();
    for spelling in ["this.value", "wrong", "5", "u64"] {
        let at = code.text.find(spelling).unwrap();
        assert_eq!(code.original_offset(at), src.find(spelling).unwrap());
        assert_eq!(line_col(src, code.original_offset(at)).0, 3);
    }
    let generated = code.text.find("struct").unwrap();
    assert_eq!(code.original_offset(generated), src.find("class").unwrap());
    assert!(
        code.segments
            .windows(2)
            .all(|w| w[0].generated < w[1].generated)
    );
    assert_eq!(line_col("é日本!", "é日".len()), (1, 3));
}

#[test]
fn infer_entry_for_files_with_several_namespaces() {
    let src =
        compile("namespace app.a\nfn dummy() {}\nnamespace app.b\npub fn main() {}\nnamespace c")
            .unwrap();
    assert_eq!(
        entry_point(&src).unwrap(),
        ("app".to_string(), "app.b.main".to_string())
    );
    assert_eq!(
        entry_point(&compile("pub fn main() {}").unwrap())
            .unwrap()
            .1,
        "main"
    );
}

#[test]
fn reports_located_errors() {
    for (bad, code) in [
        ("}", "BPP002"),
        ("r#\"unfinished", "BPP003"),
        ("{", "BPP004"),
        ("/* comment", "BPP005"),
        ("\"unclosed", "BPP006"),
        ("class X<T {}", "BPP101"),
        ("fn f() => ;", "BPP102"),
        ("class X<T, T> {}", "BPP103"),
        ("class A(foo) {}", "BPP104"),
        ("class C(a:i64, a:i64) {}", "BPP105"),
        ("class C(n:) {}", "BPP106"),
        ("pub extend X {}", "BPP107"),
        ("class A", "BPP108"),
        ("class C() { x: u8 }", "BPP109"),
        ("class C { fn f() }", "BPP110"),
        ("class C { fn f() {} fn f() {} }", "BPP111"),
        ("class C { fn new() {} }", "BPP112"),
        ("class C { fn f(this: C) {} }", "BPP114"),
        ("guard x {}", "BPP201"),
        ("repeat {}", "BPP202"),
        ("let x := 2", "BPP203"),
        ("x :=", "BPP204"),
        ("new Counter", "BPP205"),
        ("|> f", "BPP301"),
        ("y |> f(_, _)", "BPP302"),
        ("x |>", "BPP303"),
        ("x |> .f(_)", "BPP304"),
    ] {
        let input = format!("// line one\n{bad}");
        let e = compile(&input).unwrap_err();
        assert_eq!(e.code, code, "{bad}");
        assert!(e.display("a.bpp", &input).starts_with("a.bpp:2:"), "{bad}");
    }
}

#[test]
fn rejects_excessive_nesting() {
    let text = format!("{}x{}", "(".repeat(200), ")".repeat(200));
    assert_eq!(compile(&text).unwrap_err().code, "BPP001");
}

#[test]
fn handles_long_flat_chains() {
    let source = format!("input(){}", " |> tick".repeat(4000));
    let out = compile(&source).unwrap();
    assert_eq!(out.text.matches("tick(").count(), 4000);
    assert_eq!(out.text.matches("input()").count(), 1);
    assert_eq!(out.original_offset(out.text.find("input").unwrap()), 0);
}

#[test]
fn arbitrary_fragments_never_panic_or_map_past_the_input() {
    let words = [
        "class", "a", "T", "pub", "new", "fn", "(", ")", "{}", "[]", "()", "=>", "++", "|>", ",",
        ";", "<", ">", ":", ":=", "guard", "else", "repeat", "as", ".", "{}", "🌙", "$", "/*",
        "*/", "\"", "\\", "\n", "r#", "static", "move", "_", "Self",
    ];
    let mut seed = 101u64;
    for _ in 0..10000 {
        let mut input = String::new();
        for _ in 0..(seed % 18 + 1) {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            input.push_str(words[(seed >> 32) as usize % words.len()]);
            if seed & 2 == 0 {
                input.push(' ');
            }
        }
        let mut index = bloodpp::navigation::Navigation::default();
        let _ = index.add("file", &input);
        let _ = index.definition("file", input.len() / 2);
        let _ = bloodpp::fragment(&input);
        let _ = bloodpp::default_numbers(&input);
        if let Ok(formatted) = bloodpp::format_source(&input) {
            assert_eq!(
                bloodpp::format_source(&formatted).as_ref(),
                Ok(&formatted),
                "{input:?}"
            );
        }
        match compile(&input) {
            Ok(g) => {
                for s in &g.segments {
                    assert!(s.original <= input.len());
                    assert!(s.generated <= g.text.len());
                }
            }
            Err(e) => assert!(e.offset <= input.len()),
        }
    }
}
