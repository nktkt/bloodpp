'use strict'

const vscode = require('vscode')
const { LanguageClient } = require('vscode-languageclient/node')

let client

async function activate(context) {
    const config = vscode.workspace.getConfiguration('bloodpp')
    const command = config.get('executablePath', 'bloodpp')
    const blood = config.get('bloodPath', '')
    const args = ['lsp', '--debounce', String(config.get('debounceMs', 180))]
    if (blood) args.push('--blood', blood)
    if (!config.get('typeCheck', true)) args.push('--syntax-only')
    const watcher = vscode.workspace.createFileSystemWatcher('**/*.{bpp,bloodpp,blood,lock,c,h,cpp,hpp}')
    context.subscriptions.push(watcher)
    client = new LanguageClient('bloodpp', 'Blood++', { command, args }, {
        synchronize: { fileEvents: watcher },
        documentSelector: [{ language: 'bloodpp', scheme: 'file' }, { language: 'bloodpp', scheme: 'untitled' }]
    })
    context.subscriptions.push(vscode.commands.registerCommand('bloodpp.showTranslation', async () => {
        const doc = vscode.window.activeTextEditor?.document
        if (doc?.languageId !== 'bloodpp') return
        const content = await client.sendRequest('bloodpp/emit', { textDocument: { uri: doc.uri.toString() } })
        if (typeof content !== 'string') {
            vscode.window.showWarningMessage('Resolve Blood++ syntax errors before previewing the translation.')
            return
        }
        const generated = await vscode.workspace.openTextDocument({ content, language: 'blood' })
        await vscode.window.showTextDocument(generated, { viewColumn: vscode.ViewColumn.Beside, preview: true })
    }))
    await client.start()
}

async function deactivate() {
    if (client) await client.stop()
}

module.exports = { activate, deactivate }
