// Builds the extension host and the matching Rust protocol table from vendor/vscode.
//
//   vendor/exthost-dist/exthost.mjs         the host, started with plain Node
//   crates/exthost/src/protocol.rs          service ids and method names, checked in
//
// Service ids are positions in extHost.protocol.ts and shift between VS Code versions, so both
// outputs must always come from the same commit.
import { build } from 'esbuild';
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync, mkdirSync, copyFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const vscode = path.join(root, 'vendor/vscode');
const dist = path.join(root, 'vendor/exthost-dist');
const pinned = readFileSync(path.join(root, 'tools/exthost/VSCODE_COMMIT'), 'utf8').trim();
const commit = execFileSync('git', ['-C', vscode, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
if (commit !== pinned) {
	throw new Error(`vendor/vscode is at ${commit}, but VSCODE_COMMIT pins ${pinned}`);
}
const version = JSON.parse(readFileSync(path.join(vscode, 'package.json'), 'utf8')).version;
const product = JSON.parse(readFileSync(path.join(vscode, 'product.json'), 'utf8'));
Object.assign(product, { version, commit });

const shared = {
	bundle: true,
	platform: 'node',
	format: 'esm',
	target: 'node22',
	nodePaths: [path.join(root, 'tools/exthost/node_modules')],
	logLevel: 'error',
};

mkdirSync(dist, { recursive: true });
const hostConfig = { tsconfig: path.join(vscode, 'src/tsconfig.json') };
const result = await build({
	...shared,
	...hostConfig,
	stdin: {
		contents: `import './vs/workbench/api/node/extensionHostProcess.ts';`,
		resolveDir: path.join(vscode, 'src'),
		loader: 'ts',
	},
	outfile: path.join(dist, 'exthost.mjs'),
	// Loaded on demand, and only by features we do not provide yet.
	external: ['@vscode/ripgrep-universal', 'kerberos', 'vsda', '@vscode/windows-*', 'electron'],
	alias: {
		'@vscode/spdlog': path.join(root, 'tools/exthost/spdlog-shim.mjs'),
		'@vscode/native-watchdog': path.join(root, 'tools/exthost/watchdog-shim.mjs'),
	},
	banner: {
		js: [
			`import { createRequire as __createRequire } from 'node:module';`,
			`const require = __createRequire(import.meta.url);`,
			`globalThis._VSCODE_PRODUCT_JSON = ${JSON.stringify(product)};`,
			`globalThis._VSCODE_PACKAGE_JSON = ${JSON.stringify({ version })};`,
			`globalThis._VSCODE_FILE_ROOT = import.meta.dirname;`,
		].join('\n'),
	},
	sourcemap: 'linked',
	metafile: true,
});

const protocolSource = 'src/vs/workbench/api/common/extHost.protocol.ts';
const table = path.join(dist, 'protocol-table.mjs');
await build({
	...shared,
	...hostConfig,
	stdin: {
		contents: `export { MainContext, ExtHostContext } from './vs/workbench/api/common/extHost.protocol.ts';`,
		resolveDir: path.join(vscode, 'src'),
		loader: 'ts',
	},
	outfile: table,
});
const { MainContext, ExtHostContext } = await import(table);

// Which interface belongs to which service, e.g. `MainThreadCommands: createProxyIdentifier<MainThreadCommandsShape>`.
const source = readFileSync(path.join(vscode, protocolSource), 'utf8');
const shapes = new Map(
	[...source.matchAll(/(\w+): createProxyIdentifier<(\w+)>/g)].map(m => [m[1], m[2]]));
// A cancellable method takes its token last. The token is a message type, not an argument.
const methodsIn = body => body.split(/^\t(?=\$)/m).slice(1).map(text => ({
	name: text.match(/^\$\w+/)[0],
	cancellable: /:\s*CancellationToken\s*\)/.test(text.split(/;\s*$/m)[0]),
}));
const methods = new Map();
for (const [, name, bases, body] of source.matchAll(/^export interface (\w+)(?: extends ([^{]+))? \{\n([\s\S]*?)^\}/gm)) {
	methods.set(name, { bases: (bases ?? '').split(',').map(b => b.trim()), own: methodsIn(body) });
}
const allMethods = shape => {
	const found = methods.get(shape);
	const all = found ? [...found.bases.flatMap(allMethods), ...found.own] : [];
	return [...new Map(all.map(m => [m.name, m])).values()];
};

const screaming = s => s.replace(/([a-z0-9])([A-Z])/g, '$1_$2').replace(/([A-Z]+)([A-Z][a-z])/g, '$1_$2').toUpperCase();
const seen = new Set();
const services = (context, side) => Object.entries(context).map(([key, id]) => {
	if (!shapes.has(key)) {
		throw new Error(`no interface found for ${key}`);
	}
	if (seen.has(id.nid) || id.nid > 255) {
		throw new Error(`service id ${id.nid} is repeated or does not fit the wire format`);
	}
	seen.add(id.nid);
	return { name: id.sid, nid: id.nid, side, methods: allMethods(shapes.get(key)) };
});
const main = services(MainContext, 'main');
const ext = services(ExtHostContext, 'ext');
const service = s => `    pub const ${screaming(s.name)}: Service = Service {\n        id: ${s.nid},\n        name: "${s.name}",\n        methods: &[${s.methods.map(m => `Method { name: "${m.name}", cancellable: ${m.cancellable} }`).join(', ')}],\n    };\n`;
const module = (name, doc, list) => `/// ${doc}\npub mod ${name} {\n    use super::{Method, Service};\n\n${list.map(service).join('')}\n    pub const ALL: &[Service] = &[${list.map(s => screaming(s.name)).join(', ')}];\n}\n`;
const rust = path.join(root, 'crates/exthost/src/protocol.rs');
writeFileSync(rust, [
	`// Generated by tools/exthost/build.mjs from VS Code ${version}. Do not edit.\n`,
	`pub const VSCODE_VERSION: &str = "${version}";`,
	`pub const VSCODE_COMMIT: &str = "${commit}";\n`,
	`#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct Service {\n    pub id: u8,\n    pub name: &'static str,\n    pub methods: &'static [Method],\n}\n`,
	`#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct Method {\n    pub name: &'static str,\n    pub cancellable: bool,\n}\n`,
	module('main_thread', 'Services the editor provides to the extension host.', main),
	module('ext_host', 'Services the extension host provides to the editor.', ext),
].join('\n'));
execFileSync('rustfmt', ['--edition', '2024', rust]);

// VS Code's own extensions, built from the same source.
const bundled = {
	'json-language-features': {
		'client/dist/node/jsonClientMain': 'client/src/node/jsonClientMain.ts',
		'server/dist/node/jsonServerMain': 'server/src/node/jsonServerMain.ts',
	},
};
for (const [name, entryPoints] of Object.entries(bundled)) {
	const from = path.join(vscode, 'extensions', name);
	const to = path.join(dist, 'extensions', name);
	await build({
		...shared,
		tsconfigRaw: {},
		format: 'cjs',
		absWorkingDir: from,
		entryPoints: Object.fromEntries(Object.entries(entryPoints).map(([out, file]) => [out, path.join(from, file)])),
		outdir: to,
		mainFields: ['module', 'main'],
		external: ['vscode'],
		alias: { '@vscode/extension-telemetry': path.join(root, 'tools/exthost/telemetry-shim.mjs') },
	});
	const manifest = JSON.parse(readFileSync(path.join(from, 'package.json'), 'utf8'));
	manifest.main = manifest.main.replace('/out/', '/dist/');
	manifest.publisher ??= 'vscode';
	writeFileSync(path.join(to, 'package.json'), JSON.stringify(manifest, null, 2));
	copyFileSync(path.join(from, 'package.nls.json'), path.join(to, 'package.nls.json'));
}

const size = Object.values(result.metafile.outputs).reduce((n, o) => Math.max(n, o.entryPoint ? o.bytes : 0), 0);
const count = list => `${list.length} services, ${list.reduce((n, s) => n + s.methods.length, 0)} methods`;
console.log(`VS Code ${version}: host ${(size / 1e6).toFixed(1)} MB; editor side ${count(main)}; host side ${count(ext)}`);
