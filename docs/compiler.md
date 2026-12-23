# Compiler guide

## Rust API

The library transforms a UTF-8 unit in memory. The CLI owns file selection, package staging and subprocesses.

```rust
let unit = bloodpp::compile("fn square(n: i64) -> i64 => n * n").unwrap();
assert_eq!(unit.text, "fn square(n: i64) -> i64 { n * n }");
let pos = unit.text.find("n * n").unwrap();
assert_eq!(unit.original_offset(pos), 28);
```

A `Diagnostic` carries a stable code, original byte offset and message. `display` renders the source line and caret.

## Passes

1. `lex.rs` scans delimiter groups, raw strings, comments and interpolations. Tokens own byte spans. Unmodified gaps preserve whitespace.
2. `declarations.rs` parses classes, generics, extensions and expression functions. It generates ordinary structs, constructors and companion functions, introducing the appropriate receiver mode.
3. `expressions.rs` handles statements and paths, then composes a pipeline by emitting its stage prefixes in reverse order, the input once and its suffixes in forward order.
4. `source.rs` composes the byte mappings at every pass. `project.rs` stages the package and rewrites Blood's diagnostic coordinates and excerpts.
5. The driver runs the selected Blood compiler with an argument vector. For `run` it executes the resulting native program from the caller's working directory.

## Map format

Each segment records a zero-based `generated` byte position and its `original` source byte position. Select the last segment whose start is at or before the queried byte. For a copied segment, add the distance from the generated start. For a synthetic segment use the original position directly. A generated receiver, for instance, points to the method declaration. The original positions need not increase because lowering can reorder code.

## Validation

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked -- --include-ignored --test-threads=2
```

The fast tests exercise grammar boundaries, interpolation, source positions, erroneous inputs, CLI behavior and input preservation. Tests marked `ignored` require the Blood toolchain. They compile and run native programs, check all examples, propagate command arguments and exit status, and verify backend errors for incorrect types and reuse after a move.

When adding syntax, include a successful translation, a negative test and a real Blood example where applicable. Keep `.blood` input byte-for-byte unchanged.
