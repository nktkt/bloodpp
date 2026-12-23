'use strict'

const vscode = require('vscode')
const { LanguageClient } = require('vscode-languageclient/node')

let client

async function activate(context) {
    const command = vscode.workspace.getConfiguration('bloodpp').get('executablePath', 'bloodpp')
    client = new LanguageClient('bloodpp', 'Blood++', { command, args: ['lsp'] }, {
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
