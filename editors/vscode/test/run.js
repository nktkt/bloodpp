// Executed by VS Code's Extension Development Host.
const vscode = require('vscode')
const assert = require('node:assert/strict')
const delay = ms => new Promise(resolve => setTimeout(resolve, ms))

async function until(check, message) {
    for (let i = 0; i < 80; i++) {
        const value = await check()
        if (value) return value
        await delay(75)
    }
    assert.fail(message)
}

exports.run = async function () {
    const doc = await vscode.workspace.openTextDocument({
        language: 'bloodpp',
        content: 'class Meter(value: u64) { fn read() -> u64 => this.value }\n'
    })
    const editor = await vscode.window.showTextDocument(doc)
    const extension = vscode.extensions.getExtension('nktkt.bloodpp')
    assert.ok(extension)
    await extension.activate()
    const outline = await until(async () => {
        const symbols = await vscode.commands.executeCommand('vscode.executeDocumentSymbolProvider', doc.uri)
        return symbols?.find(s => s.name === 'Meter')
    }, 'No class in document outline')
    assert.equal(outline.children[0].name, 'read')

    await vscode.commands.executeCommand('bloodpp.showTranslation')
    const preview = vscode.window.activeTextEditor.document
    assert.match(preview.getText(), /fn Meter\.read\(this: Meter\)/)
    await vscode.window.showTextDocument(doc, editor.viewColumn)
    await editor.edit(edit => edit.insert(new vscode.Position(1, 0), 'fn broken() {'))
    await until(() => vscode.languages.getDiagnostics(doc.uri).some(d => d.code === 'BPP004'), 'No syntax diagnostic')
    console.log('Blood++ outline, preview and diagnostics OK')
}
