# Blood++

[![CI](https://github.com/nktkt/bloodpp/actions/workflows/ci.yml/badge.svg)](https://github.com/nktkt/bloodpp/actions/workflows/ci.yml)
[日本語](README.ja.md) · [Language reference](docs/language.md) · [CLI](docs/cli.md) · [Examples](examples/)

Blood++ adds value classes, extension methods and pipelines to [Blood](https://blood-lang.org/). The `bloodpp` command translates `.bpp` and `.bloodpp` sources into ordinary Blood. The official Blood compiler checks types, ownership and effects and produces native code or WebAssembly. You can inspect the translation with `bloodpp emit`.

```rust
namespace hello

@derive(Copy)
pub class Counter(value: u64 = 0) {
    pub mut fn tick() { this.value++ }
    pub fn read() -> u64 => this.value
}

priv fn twice(n: u64) -> u64 => n * 2

pub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {
    counter := new Counter()
    repeat 3 { counter.tick() }
    answer := counter.read() |> twice
    std.sys.Stdio.write_out("Hello, Blood++! 3 × 2 = $answer\n")?
}
```

## Get started

Download [Blood++ v0.1.0](https://github.com/nktkt/bloodpp/releases/tag/v0.1.0) for macOS arm64, Linux x86-64 or Linux arm64. Extract the archive, enter its directory and run `./bloodpp --version`. To call it from anywhere, put the executable on your `PATH`. Each archive includes the examples below.

For checking, testing and native builds, install [Blood 0.0.19](https://github.com/anomalyco/blood/releases/tag/v0.0.19) with its standard library. Follow [Blood's platform instructions](https://github.com/anomalyco/blood/tree/v0.0.19#get-started) for native builds. `emit` and `lsp` work without a Blood installation.

### Build from source

Install [Rust](https://rustup.rs/) 1.89 or later, then run the following commands.

```sh
git clone https://github.com/nktkt/bloodpp.git
cd bloodpp
cargo install --locked --path .
bloodpp doctor
bloodpp run examples/hello.bpp
```

Expected output is `Hello, Blood++! 3 × 2 = 6`.

```sh
bloodpp new my-app
cd my-app
bloodpp check
bloodpp test
bloodpp run
bloodpp build --release -o app
./app
```

To use a specific compiler, set `BLOODPP_BLOOD` or pass `--blood /path/to/blood`. By default the driver searches `PATH` and then `~/.blood/bin/blood`.

## Explore the language

| Try | What it demonstrates |
| --- | --- |
| `bloodpp emit examples/hello.bpp` | A class lowered to a struct, constructor and companion functions |
| `bloodpp run examples/pipeline.bpp -- 12` | Input parsing and a placeholder in a pipeline, producing `720 seconds` |
| `bloodpp run examples/generics.bloodpp` | Generic types, borrowed results, moving fields and `extend` |
| `bloodpp test examples/settings.bpp` | A custom factory, typed effects and an in-memory file system |
| `bloodpp test examples/ledger` | A mixed Blood++ and Blood package with a property test |
| [Geometry](docs/cli.md#native-libraries-and-webassembly) | A library called from C and JavaScript |

A file argument builds a standalone unit. Pass the **package directory** to include sibling files and its manifest. Existing `.blood` files pass through unchanged. The driver translates into a temporary directory and maps compiler errors back to the original source.

## Editor support

The [VS Code extension](editors/vscode/) includes syntax highlighting, snippets and a side-by-side Blood preview. Other editors can launch `bloodpp lsp` over stdio. See [editor setup](docs/cli.md#editors) for the server's capabilities.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
# Include end-to-end tests with Blood installed
cargo test --locked -- --include-ignored
```

The Rust library exposes `bloodpp::compile`, source maps and diagnostics. See [the compiler guide](docs/compiler.md) for the lowering passes and test strategy.

## Status

Independent project. Version 0.1 targets **Blood 0.0.19**, an early pre-alpha toolchain. The language extensions are specified in the [reference](docs/language.md). Classes have Blood value semantics. The backend determines supported platforms and carries the [upstream limitations](https://github.com/anomalyco/blood/tree/v0.0.19).

## License

[MIT](LICENSE) © 2026 nktkt.
