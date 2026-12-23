const vscode = require('vscode');

exports.activate = async () => {
	const { document } = vscode.window.activeTextEditor;
	const insert = text => {
		const edit = new vscode.WorkspaceEdit();
		edit.insert(document.uri, new vscode.Position(0, 0), text);
		return vscode.workspace.applyEdit(edit);
	};
	await insert('first ');
	// Must already include the edit above.
	const pressed = await vscode.window.showInformationMessage(document.lineAt(0).text, 'Go on', 'Stop');
	await insert(`${pressed}: `);
};
