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
- `test` supports `--list`, `-k TEXT` and `--release`. Pass more Blood test flags after `--`, for example `bloodpp test examples/ledger -- --seeds 20`. Staged inputs are synchronized again on the next build.
- `run` builds a temporary executable and starts it in your current working directory with inherited input and output. Arguments follow `--`. A nonzero status propagates to the caller.
- `build` writes an executable to `target/bloodpp/<name>` by default. Use `-o PATH` to select an output. Native executables default to `--dev`. Use `--release` for optimization. `build` and `run` accept `--entry namespace.function`.
- `doctor` prints the selected compiler and its version. Selection order is `--blood PATH`, `BLOODPP_BLOOD`, `PATH` and `~/.blood/bin/blood`.

## Source selection

Without a source argument, `check`, `lint`, `test`, `build` and `run` use the current directory.

| Argument | Scope |
| --- | --- |
| File | One standalone unit with a generated manifest. The driver looks for the namespace containing `fn main`. |
| Directory | Tree rooted at a `package.blood` or `workspace.blood` manifest. Include all local workspace members under this root. |

The driver works in an isolated directory. It translates `.bpp` and `.bloodpp` to `.blood`, copies plain Blood files, lockfiles, and common C, C++, Objective-C, assembly and archive files. Hidden paths, symlinks, `target`, `node_modules` and `__pycache__` are skipped. Two files cannot produce the same output path. A package that needs other assets or dependencies outside the root can use `emit` to create a normal Blood source tree and run the official tool there.

Pass a package root for FFI or dependencies. New standalone packages and workspaces pin Blood 0.0.19. A package created under a workspace inherits its root pin. A standalone file uses your selected Blood version. Building packages and running tests or programs can execute code. Use sources you trust.

## Incremental compilation

`check`, `lint`, `test`, `build`, `run` and `watch` keep a private mirror under `.bloodpp/` in the project root or beside a standalone file. Each input gets its own cache. Blood++ compares source contents, reuses unchanged translations and maps, and writes only changed files to the mirror. Deleted files leave the mirror on the next successful sync. Blood uses its compilation store to recheck dependent definitions and select affected tests. A change to a shared definition can invalidate other files.

```sh
bloodpp check examples/ledger --cache-stats
bloodpp check examples/ledger --cache-stats
bloodpp test examples/ledger --no-cache
bloodpp clean examples/ledger
```

The second check should report `compiled=0 reused=2 written=0 removed=0` on stderr. `compiled` and `reused` count Blood++ files, while `written` and `removed` include manifests, plain Blood and assets. The official compiler still runs on each request.

- Add `.bloodpp/` to `.gitignore`. It may contain copies of source, diagnostics data and native objects. Do not share caches between users.
- `--cache-dir DIR` or `BLOODPP_CACHE_DIR` moves the parent of `.bloodpp/`. Supply the same option to `clean`. The command removes one input's cache and leaves build outputs and other inputs alone.
- `--no-cache` or `BLOODPP_NO_CACHE=true` uses a disposable directory. A read-only project also falls back to a temporary directory when using the default location.
- Compilation for a given cache is serialized. `run` releases the lock before the program starts. `emit`, `fmt` and `pkg` do not require the build cache. The REPL and language server use independent temporary directories.

## Formatting

```sh
bloodpp fmt src tests
bloodpp fmt --check examples
bloodpp fmt --stdout examples/hello.bpp
echo 'fn twice(n:u64)->u64=>n*2' | bloodpp fmt -
```

`fmt` defaults to the current directory and recursively formats `.bpp` and `.bloodpp` files. It uses four spaces, keeps the first line-ending style, aligns nested blocks and pipeline stages, spaces operators and leaves literal bodies intact. Plain `.blood` files are skipped. Formatting validates the selected sources and compares the generated token trees before writing changes. Each modified file is replaced atomically with its original permissions.

Use `--check` in CI. It lists paths that would change and returns status 1 if any need formatting. `--stdout` expects one file. With `-` the formatter reads stdin and writes to stdout unless checking. A syntax error produces a diagnostic and a nonzero exit code.

## Watch mode

```sh
bloodpp watch examples/ledger
bloodpp watch examples/hello.bpp --mode check --interval 100 --debounce 200
bloodpp watch examples/geometry --mode test
bloodpp watch examples/ledger --mode build --release -o target/ledger --count 1
```

Each watcher runs immediately, then polls the selected inputs for content changes, additions, renames and removals. Generated caches and `target` are ignored. The default `--mode all` builds a native executable and then tests it. A failed build skips that cycle's tests. Choose `check`, `build` or `test` to run one step. Libraries without an entry point can use `--mode test`. `--entry` selects a workspace entry for building.

`--interval` is the poll interval in milliseconds (default 200, minimum 10). `--debounce` waits for edits to settle (default 150 ms). An edit during compilation triggers a later cycle. Errors leave the watcher running. Stop with Ctrl+C or specify `--count N` to return the last cycle's exit code after N cycles, including the initial one.

## Interactive execution

Run `bloodpp repl`. The following transcript shows a session without prompts.

```text
fn twice(n: u64) -> u64 => n * 2
x := 21u64
x |> twice
42
x++
x
22
:type x
u64
:quit
```

Use `-e` repeatedly for scripts. Passing a source file loads its declarations first.

```sh
bloodpp repl -e 'n := 6u64' -e 'n * 7'
bloodpp repl examples/hello.bpp -e 'Counter.new(21).read() |> twice'
```

| Command | Action |
| --- | --- |
| `:help` | List commands |
| `:type EXPR` | Ask the compiler for the inferred type without executing the expression |
| `:exec CODE` | Run a statement once with host services |
| `:load FILE` | Replace the session with declarations from one file. Its `main` is exposed as `repl_main`. |
| `:show` | Print retained input |
| `:undo` | Drop the last retained entry |
| `:cancel` | Discard an unfinished multiline entry |
| `:reset` | Clear the entire session |
| `:quit` or `:q` | Exit. EOF works too. |

The REPL checks each entry with Blood and compiles executable entries for the host. Multiline input continues through open delimiters or a trailing operator. Expressions use `std.Show`. Add `@derive(Show)` to a value type or display one of its fields. Where numeric literals have no type from context the REPL retries with numeric suffixes. Explicit suffixes such as `42i32` give precise control.

The session reconstructs state by evaluating accepted, service-free inputs again for each new native program. Mutations are retained. An entry that fails to check, build or execute stays out of the history. Entries requiring host services such as `std.sys.Stdio` run once and do not retain bindings. Use `:exec` for side effects, especially if code provides its own services internally. The REPL runs trusted native code in your working directory. For long programs, dependencies or other service sets, use `bloodpp run` with a package.

Piped input continues after errors and exits nonzero if any entry failed. `-e` stops on the first error. Interactive errors return to the prompt.

## Package management

`pkg` works at the original manifest. Blood resolves, fetches and verifies dependencies using its own manifest, lockfile, capability and Git revision rules. Run commands from the package directory or pass `-C DIR` / `--project DIR`. Use `--json` for Blood's machine-readable response.

```sh
bloodpp new report
bloodpp pkg -C report add csv --dry-run
bloodpp pkg -C report add csv
bloodpp pkg -C report why csv
bloodpp pkg -C report info csv --json
bloodpp pkg -C report update csv --dry-run
bloodpp pkg -C report lock --offline
bloodpp pkg -C report fetch --offline
bloodpp test report
bloodpp pkg -C report remove csv
```

`add` accepts a first-party name, a Git reference such as `github:owner/project@v1.0.0` or a path to a local workspace member. Git URLs accept one of `--tag`, `--rev` and `--branch`, with an optional `--path` within the repository. Use `--name` if the package name differs from its directory. `--test` adds or removes a test dependency. Review capability grants before using `--caps`, `--allow-ffi` or `--allow-callback`. See `blood guide packages` for Blood's trust model.

`add`, `remove` and `update` accept `--dry-run`. `--offline` prevents downloading missing dependencies during `add`, `update`, `lock` or `fetch`. Commit `package.blood` and `package.lock` together. Run `lock` after manual manifest edits. `install` is an alias for `fetch`.

Local Blood++ libraries live in the same workspace. The commands below create a self-contained example in a new directory.

```sh
bloodpp new calc-workspace --workspace
cd calc-workspace
bloodpp new packages/math --lib
bloodpp new packages/app
bloodpp pkg -C packages/app add ../math --offline
bloodpp check
bloodpp test
bloodpp build --entry app.main -o target/app
```

For distribution via Git, export the library as a plain Blood tree, for example `bloodpp pkg -C packages/math export ../math-blood`. Use a new output directory. The exported tree can be committed and tagged for consumers using Blood's Git resolver. Remote dependencies must contain plain Blood sources. The `export` operation does not publish anything.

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

Use the [VS Code extension](../editors/vscode/) or configure an LSP client to launch `bloodpp lsp` for `*.bpp` and `*.bloodpp`. It uses [LSP](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/) over stdio, accepts both full and incremental updates and uses UTF-16 positions.

The front end reports syntax errors immediately. After `--debounce` milliseconds (default 180), a background worker runs `blood check` against a temporary mirror of the package or workspace, including unsaved changes from open files. Stale results are discarded. The server does not build or run your program. Use `bloodpp lsp --syntax-only` to disable compiler subprocesses.

- **Go to definition** and **find references** work with lexical bindings and package declarations. When more than one receiver can match a method, the server can decline to guess.
- **Rename** and **prepare rename** operate on local bindings, parameters, loop variables and pattern bindings. The server rejects keywords, invalid names and conflicts. It includes interpolated variables and skips comments and literal text.
- **Document formatting** uses `bloodpp fmt`. Document symbols, keyword hover and completion are also available.
- The custom `bloodpp/emit` request accepts `{"textDocument":{"uri":"file:///example.bpp"}}` for an open document and returns translated text or `null` on a syntax error.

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
