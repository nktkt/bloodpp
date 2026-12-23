# Command-line guide

Run `bloodpp --help` or `bloodpp <command> --help` for the options in your build.

## Build a program

```sh
bloodpp doctor
bloodpp new my-app
bloodpp check my-app
bloodpp lint my-app
bloodpp test my-app -k ticks
bloodpp run my-app
bloodpp build my-app --release -o target/app
```

- `new PATH [--name NAME] [--lib]` creates a new directory with a manifest, source and test. The package name defaults to the directory name with hyphens converted to underscores. Use lowercase letters, digits and underscores, starting with a letter.
- `check` invokes the Blood type and ownership checks. `lint` runs the Blood linter. The compiler reports failures against the original file where location data is available.
- `test` supports `--list`, `-k TEXT` and `--release`. Pass more Blood test flags after `--`, for example `bloodpp test examples/ledger -- --seeds 20`. Changes made by tests to staged files are temporary.
- `run` builds a temporary executable and starts it in your current working directory with inherited input and output. Arguments follow `--`. A nonzero status propagates to the caller.
- `build` writes an executable to `target/bloodpp/<name>` by default. Use `-o PATH` to select an output. Native executables default to `--dev`. Use `--release` for optimization. `build` and `run` accept `--entry namespace.function`.
- `doctor` prints the selected compiler and its version. Selection order is `--blood PATH`, `BLOODPP_BLOOD`, `PATH` and `~/.blood/bin/blood`.

## Source selection

Without a source argument, `check`, `lint`, `test`, `build` and `run` use the current directory.

| Argument | Scope |
| --- | --- |
| File | One standalone unit with a generated manifest. The driver looks for the namespace containing `fn main`. |
| Directory | Tree rooted at a `package.blood` or `workspace.blood` manifest. Include all local workspace members under this root. |

The driver works in a temporary directory. It translates `.bpp` and `.bloodpp` to `.blood`, copies plain Blood files, lockfiles, and common C, C++, Objective-C, assembly and archive files. Hidden paths, symlinks, `target`, `node_modules` and `__pycache__` are skipped. Two files cannot produce the same output path. A package that needs other assets, dependencies outside the root or a persistent compiler cache can use `emit` to create a normal Blood source tree and run the official tool there.

Pass a package root for FFI or dependencies. Packages created by `new` pin Blood 0.0.19. A standalone file uses your selected Blood version. Building packages and running tests or programs can execute code. Use sources you trust.

## Inspect or export translations

```sh
bloodpp emit examples/generics.bloodpp
bloodpp emit examples/hello.bpp -o target/hello.blood --map target/hello.map.json
bloodpp emit examples/ledger -o target/ledger-source
echo 'fn square(n: i64) -> i64 => n * n' | bloodpp emit -
```

`emit` is also available as `transpile`. A package output must be a new directory. `--map` applies to a single input. Maps contain a version, source path, byte unit and sorted `segments`. See [the compiler guide](compiler.md) for lookup rules.

## Native libraries and WebAssembly

The [geometry package](../examples/geometry/) exports `rect_area(u32, u32) -> u64`. Its manifest declares the symbol. Build and call the library from a C program on macOS with the following commands.

```sh
bloodpp build examples/geometry --entry geometry --emit staticlib \
    --emit-header target/geometry.h -o target/libgeometry.a
clang -std=c11 -I target examples/geometry/host.c target/libgeometry.a -o target/host
target/host
```

On Linux the host link may need `-lm -ldl -pthread`. For a shared C library use `--emit cdylib` with a platform-appropriate filename. `--emit dylib` selects Blood's runtime-sharing image. `--emit ir` produces a directory of LLVM IR shards. Supply `-o` for all non-executable outputs.

With Clang 19 or later, `wasm-ld` from the same LLVM release and Node.js installed, run the same code as a WebAssembly module.

```sh
bloodpp build examples/geometry --entry geometry --target wasm32-unknown-unknown \
    --emit cdylib -o target/geometry.wasm
node examples/geometry/check.mjs target/geometry.wasm
```

The script checks two results, including a product greater than 32 bits. JavaScript receives Blood `u64` values as `BigInt`. Run `blood guide ffi` for host requirements and other targets.

For Ubuntu 24.04 install `clang-19` and `lld-19`. If the default Clang is older, set `BLOOD_CC=/usr/bin/clang-19` and `BLOOD_WASM_LD=/usr/bin/wasm-ld-19`. Blood 0.0.19 emits [LLVM IR with the `nuw` flag](https://releases.llvm.org/19.1.0/docs/LangRef.html#getelementptr-instruction) on this target.

## Editors

Use the [VS Code extension](../editors/vscode/) or configure an LSP client to launch `bloodpp lsp` for `*.bpp` and `*.bloodpp`. It uses [LSP](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/) over stdio, full document updates and UTF-16 positions.

The server provides front-end diagnostics, document symbols, keyword hover and completion from declarations in the current file. The custom `bloodpp/emit` request accepts `{"textDocument":{"uri":"file:///example.bpp"}}` for an open document and returns translated text or `null` on a syntax error. It never executes a project. Run `bloodpp check` for semantic diagnostics.

For Neovim 0.11 or later, add this to your Lua configuration.

```lua
vim.filetype.add({ extension = { bpp = "bloodpp", bloodpp = "bloodpp" } })
vim.lsp.config("bloodpp", {
  cmd = { "bloodpp", "lsp" },
  filetypes = { "bloodpp" },
  root_markers = { "workspace.blood", "package.blood", ".git" },
})
vim.lsp.enable("bloodpp")
```
