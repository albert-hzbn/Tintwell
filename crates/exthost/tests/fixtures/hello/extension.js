const vscode = require('vscode');

exports.activate = context => {
	const on = (name, run) => context.subscriptions.push(vscode.commands.registerCommand(name, run));
	const settings = () => vscode.workspace.getConfiguration('hello');

	on('hello.greet', async greeting => {
		const pressed = await vscode.window.showInformationMessage(`${greeting}, ${settings().get('name')}!`, 'Yes', 'No');
		await context.globalState.update('pressed', pressed);
		return { pressed, stored: context.globalState.get('pressed'), version: vscode.version };
	});
	on('hello.read', () => vscode.workspace.textDocuments.map(d => ({
		text: d.getText(), version: d.version, language: d.languageId, file: d.uri.fsPath,
	})));
	on('hello.fail', () => { throw new Error('deliberate failure'); });
	on('hello.spin', ms => { for (const end = Date.now() + ms; Date.now() < end;); return 'done'; });
	on('hello.unsupported', () => vscode.window.showOpenDialog({}));
	on('hello.files', async path => {
		const { fs, Uri } = { fs: vscode.workspace.fs, Uri: vscode.Uri };
		const folder = Uri.file(path);
		const file = name => Uri.joinPath(folder, name);
		const code = promise => promise.then(() => 'none', e => e.code);
		await fs.createDirectory(file('sub'));
		await fs.writeFile(file('a.txt'), Buffer.from('héllo'));
		await fs.copy(file('a.txt'), file('b.txt'));
		return {
			read: Buffer.from(await fs.readFile(file('b.txt'))).toString(),
			size: (await fs.stat(file('b.txt'))).size,
			names: (await fs.readDirectory(folder)).sort(),
			missing: await code(fs.stat(file('none'))),
			overwrite: await code(fs.rename(file('a.txt'), file('b.txt'))),
			trash: await code(fs.delete(file('a.txt'), { useTrash: true })),
			unknown: await code(fs.stat(Uri.parse('nowhere:/x'))),
		};
	});
	on('hello.edit', async () => {
		const editor = vscode.window.activeTextEditor;
		const done = await editor.edit(e => e.replace(new vscode.Range(0, 0, 0, 3), 'ONE'));
		return [done, editor.document.getText()];
	});
	on('hello.editAll', () => {
		const edit = new vscode.WorkspaceEdit();
		for (const document of vscode.workspace.textDocuments) {
			const line = document.lineAt(0);
			edit.replace(document.uri, line.range, line.text.toUpperCase());
		}
		return vscode.workspace.applyEdit(edit);
	});
	on('hello.crash', () => process.kill(process.pid, 'SIGKILL'));

	const problems = vscode.languages.createDiagnosticCollection('hello');
	const check = document => {
		const mark = settings().get('mark');
		const found = [];
		for (let at = document.getText().indexOf(mark); at >= 0; at = document.getText().indexOf(mark, at + 1)) {
			const range = new vscode.Range(document.positionAt(at), document.positionAt(at + mark.length));
			found.push(new vscode.Diagnostic(range, `found ${mark}`, vscode.DiagnosticSeverity.Warning));
		}
		problems.set(document.uri, found);
	};
	vscode.workspace.textDocuments.forEach(check);
	context.subscriptions.push(
		problems,
		vscode.workspace.onDidOpenTextDocument(check),
		vscode.workspace.onDidChangeTextDocument(e => check(e.document)),
		vscode.languages.registerHoverProvider('plaintext', {
			provideHover: (document, position) =>
				new vscode.Hover(`word: ${document.getText(document.getWordRangeAtPosition(position))}`),
		}),
	);
};
