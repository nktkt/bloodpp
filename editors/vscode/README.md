# Blood++ for VS Code

The extension recognizes `.bpp` and `.bloodpp` files. It provides syntax highlighting, snippets, inline Blood++ diagnostics, method and class outlines, keyword documentation and completion. **Blood++ → Show Generated Blood** opens the translation next to your source.

Install [bloodpp](https://github.com/nktkt/bloodpp) first. Download the VSIX from [GitHub Releases](https://github.com/nktkt/bloodpp/releases/tag/v0.1.0), then choose **Extensions → Install from VSIX** in VS Code. The extension runs `bloodpp lsp` in trusted workspaces. If the command is outside your editor's PATH, set `bloodpp.executablePath` to its absolute path and reload the window.

The server processes open documents in memory. Use `bloodpp check` in the terminal to run Blood's full type, effect and ownership checks. Use `bclass`, `bmain`, `bguard`, `brepeat` and `btest` for snippets.

## Build the extension

Run these commands inside `editors/vscode` with Node.js 22 or later.

```sh
npm ci --ignore-scripts
npx --yes @vscode/vsce@4.1.1 package
code --install-extension bloodpp-0.1.0.vsix
```

See [the license](https://github.com/nktkt/bloodpp/blob/main/LICENSE).

For the integration test, put the current build of `bloodpp` on your PATH. Launch VS Code with `--extensionDevelopmentPath="$PWD" --extensionTestsPath="$PWD/test/run.js"` from this directory, using a separate user-data directory. The test opens an untitled document, checks the method outline and preview, then introduces a syntax error and waits for its diagnostic.
