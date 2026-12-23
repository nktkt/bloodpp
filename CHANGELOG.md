# Changelog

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
