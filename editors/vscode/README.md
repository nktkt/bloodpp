# Blood++ for VS Code

Edit `.bpp` and `.bloodpp` with [Blood++ v0.2.0](https://github.com/nktkt/bloodpp/releases/tag/v0.2.0).

## Install

1. Put the matching `bloodpp` executable on your PATH or set `bloodpp.executablePath` to its absolute path.
2. Install [Blood 0.0.19](https://github.com/anomalyco/blood/releases/tag/v0.0.19) for live type, effect and ownership diagnostics. Set `bloodpp.bloodPath` if automatic detection cannot find it.
3. Download `bloodpp-0.2.0.vsix` from [GitHub Releases](https://github.com/nktkt/bloodpp/releases/tag/v0.2.0). Choose **Extensions → Install from VSIX** in VS Code and reload the window.

The extension starts `bloodpp lsp` in trusted workspaces. Keep the binary and extension versions in sync.

## Features

- Live diagnostics use unsaved changes in open documents. Set `bloodpp.debounceMs` to adjust the default 180 ms delay. Disable `bloodpp.typeCheck` to use the editor without the official compiler. Reload after changing settings.
- **Go to Definition** (F12) and **Find All References** (Shift+F12) follow local bindings and identifiable package declarations, including plain Blood siblings.
- **Rename Symbol** (F2) changes local variables, parameters and loop or pattern bindings. Conflicting names are rejected. Field names, comments and literal text stay intact.
- **Format Document** uses the same formatter as `bloodpp fmt`. It works with VS Code's format-on-save setting.
- **Blood++: Show Generated Blood** opens the translation beside the original source.
- Syntax highlighting, class and method outlines, keyword hints, completion and snippets (`bclass`, `bmain`, `bguard`, `brepeat` and `btest`) are included.

## Build and test

Inside `editors/vscode` with Node.js 22 or newer, run the following commands.

```sh
npm ci --ignore-scripts
npx --yes @vscode/vsce@4.1.1 package
code --install-extension bloodpp-0.2.0.vsix
```

For an integration test, put the current binary and Blood on your PATH. Launch VS Code with `--extensionDevelopmentPath="$PWD" --extensionTestsPath="$PWD/test/run.js"` from this directory and a separate user-data directory. The test edits an untitled document, checks preview and diagnostics, navigates to a definition, renames a variable, formats the document and verifies that fixing the error clears the diagnostic.

[MIT license](https://github.com/nktkt/bloodpp/blob/main/LICENSE)
