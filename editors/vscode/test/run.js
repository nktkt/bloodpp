// Executed by VS Code's Extension Development Host.
const vscode = require('vscode')
const assert = require('node:assert/strict')
const delay = ms => new Promise(resolve => setTimeout(resolve, ms))

async function until(check, message) {
    for (let i = 0; i < 180; i++) {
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
    const source = [
        'namespace sample',
        'class Meter(value: u64) { fn read() -> u64 => this.value }',
        'pub fn main() {',
        '    meter:=Meter.new(2)',
        '    let answer: u64 = "bad"',
        '    assert meter.read() == answer',
        '}', ''
    ].join('\n')
    await editor.edit(edit => edit.replace(new vscode.Range(doc.positionAt(0), doc.positionAt(doc.getText().length)), source))
    const diagnostic = await until(() => vscode.languages.getDiagnostics(doc.uri)
        .find(d => d.source === 'blood' && d.code === 'type_mismatch'), 'No native type diagnostic')
    assert.equal(diagnostic.range.start.line, 4)
    const pos = new vscode.Position(5, 13)
    const definitions = await vscode.commands.executeCommand('vscode.executeDefinitionProvider', doc.uri, pos)
    assert.equal(definitions[0].range.start.line, 3)
    const references = await vscode.commands.executeCommand('vscode.executeReferenceProvider', doc.uri, pos)
    assert.equal(references.length, 2)
    const rename = await vscode.commands.executeCommand('vscode.executeDocumentRenameProvider', doc.uri, pos, 'counter')
    assert.equal(rename.get(doc.uri).length, 2)
    assert.ok(await vscode.workspace.applyEdit(rename))
    assert.match(doc.getText(), /assert counter\.read\(\)/)
    const edits = await vscode.commands.executeCommand('vscode.executeFormatDocumentProvider', doc.uri, { tabSize: 4, insertSpaces: true })
    assert.ok(edits.length)
    await editor.edit(edit => edits.forEach(e => edit.replace(e.range, e.newText)))
    assert.match(doc.getText(), /counter := Meter\.new\(2\)/)
    const start = doc.getText().indexOf('"bad"')
    await editor.edit(edit => edit.replace(new vscode.Range(doc.positionAt(start), doc.positionAt(start + 5)), '2'))
    await until(() => vscode.languages.getDiagnostics(doc.uri).length === 0, 'Diagnostic persisted after fix')
    console.log('Blood++ v0.2.0 outline, preview, syntax, live checks, definition, references, rename and formatting OK')
}
