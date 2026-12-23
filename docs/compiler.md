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

## Development tools

- `cache.rs` takes an exclusive file lock per canonical input and validates a toolchain stamp. An entry contains the exact original text, translated text, source-map segments and a checksum. A changed or unreadable entry is regenerated. `project.rs` removes stale inputs from the mirror and only replaces files whose contents differ, leaving the native `.blood` store to Blood.
- `format_source` handles whitespace at gaps in the delimiter tree. It leaves quoted tokens intact and checks that lowering before and after formatting produces equivalent token trees. The CLI validates a batch before replacing files. The language server uses the same function.
- `navigation::Navigation` indexes UTF-8 ranges for declarations, lexical scopes and references. Parameter and loop scopes end with their body. A short binding becomes visible after its initializer. Name changes apply only to uses that resolve to the selected local.
- The LSP protocol thread converts between UTF-8 byte offsets and UTF-16 editor positions. The checker merges unsaved buffers with files on disk, runs Blood in a temporary mirror, then maps diagnostics through the original source segments. Publishing and generation changes share a lock so an outdated check cannot overwrite a newer result.
- The REPL uses the same compiler pipeline with an in-memory standalone input. Definitions and service-free statements become session history only after validation. Executable entries must also complete successfully. One-shot operations stay outside the history.

## Map format

Each segment records a zero-based `generated` byte position and its `original` source byte position. Select the last segment whose start is at or before the queried byte. For a copied segment, add the distance from the generated start. For a synthetic segment use the original position directly. A generated receiver, for instance, points to the method declaration. The original positions need not increase because lowering can reorder code.

## Validation

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked -- --include-ignored --test-threads=2
```

The fast tests exercise grammar boundaries, interpolation, source positions, erroneous inputs, CLI behavior and input preservation. The editor tests drive a real server over framed JSON-RPC, including unsaved dependency changes and UTF-16 edits. Tests marked `ignored` require the Blood toolchain. They compile and run native programs, check all examples, propagate command arguments and exit status, and verify backend errors for incorrect types and reuse after a move.

When adding syntax, include a successful translation, a negative test and a real Blood example where applicable. Keep `.blood` input byte-for-byte unchanged.

## Blood compatibility

The compatibility harness feeds every `.blood` file in a reference tree through the Blood++ front end and compares the result byte for byte. It also checks formatter stability by formatting every source twice. It reads source files without running any of the reference programs. CI checks the pinned upstream v0.0.19 corpus on Linux x86-64. To repeat the check locally, run the following commands from the Blood++ checkout.

```sh
git clone --depth 1 --branch v0.0.19 https://github.com/anomalyco/blood.git target/reference
cargo run --locked --release --example compatibility -- target/reference
```

## Packaging

After `cargo build --release --locked`, run `python3 tools/package.py` from a clean Git checkout on a supported host. The compressed archive under `target/` contains the executable, docs, samples and license notices. Install Blood separately.
