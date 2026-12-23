# Changelog

## 0.2.0 · 2026-12-23

Six additions for day-to-day development with Blood 0.0.19. The Blood++ language syntax and `emit` map format remain compatible with 0.1.

- Incremental compilation reuses unchanged translations, maps and Blood's compilation store. `--cache-stats`, `--cache-dir`, `--no-cache` and `clean` control reuse.
- LSP and VS Code now support live checks of unsaved buffers, UTF-16 range updates, definitions, references, local variable and parameter rename, and document formatting.
- `fmt` handles files, directories and standard input, with `--stdout` and `--check`. It verifies generated tokens before accepting edits.
- `watch` builds and tests after edits. Select an individual mode, tune polling and debounce, or limit the number of cycles.
- `repl` compiles expressions, declarations and multiline statements. Load files, inspect types and undo retained entries.
- `pkg` manages first-party, Git and local workspace dependencies via Blood and exports source trees for plain Blood users.

Existing projects should ignore `.bloodpp/`. Use the matching v0.2.0 binary and VSIX together. The [CLI guide](docs/cli.md) documents the new commands and their limits.

## 0.1.0 · 2026-12-23

First release targeting Blood 0.0.19.

- Value classes with default fields, generic parameters, factories, receiver modes and extensions.
- Pipelines with method calls, explicit argument positions and failure propagation.
- Short bindings, expression bodies, counted loops, guards, postfix updates and nested comments.
- CLI commands to create, translate, check, lint, test, build and run programs.
- Source maps and diagnostics that refer back to the original Blood++ file.
- An in-memory language server and VS Code support for `.bpp` and `.bloodpp`.
- Native, C ABI and WebAssembly examples. CI covers macOS arm64 and Linux x86-64 and arm64.

The official Blood compiler and its standard library are separate dependencies for semantic checks and code generation. The front end, preview and language server run independently.
