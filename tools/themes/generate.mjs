// Writes crates/app/src/themes.rs from the color themes in VS Code's source.
// Run tools/themes/fetch.sh first, which fetches that source. Then: node tools/themes/generate.mjs
import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { dirname, join, posix } from 'node:path';
import { fileURLToPath } from 'node:url';

const top = join(dirname(fileURLToPath(import.meta.url)), '../..');
const git = (...args) =>
	execFileSync('git', ['-C', join(top, 'vendor/vscode'), ...args], { encoding: 'utf8', maxBuffer: 1 << 26 });

/** JSON with comments and trailing commas. */
function parse(text) {
	const token = /"(?:[^"\\]|\\.)*"|\/\/[^\n]*|\/\*[\s\S]*?\*\/|,(?=(?:\s|\/\/[^\n]*|\/\*[\s\S]*?\*\/)*[}\]])/g;
	return JSON.parse(text.replace(/^\uFEFF/, '').replace(token, t => (t[0] === '"' ? t : '')));
}
const read = path => parse(git('show', `HEAD:${path}`));

function load(path) {
	const theme = read(path);
	const base = theme.include ? load(posix.join(posix.dirname(path), theme.include)) : { colors: {}, tokens: [] };
	if (theme.tokenColors && !Array.isArray(theme.tokenColors)) throw new Error(`${path}: token colors in another file`);
	const colors = { ...base.colors, ...theme.colors };
	return { colors, tokens: [...base.tokens, ...(theme.tokenColors ?? [])] };
}

// Colors are [red, green, blue, alpha], from 0 to 1.
function color(hex) {
	let digits = hex.slice(1);
	if (digits.length < 6) digits = [...digits].map(d => d + d).join('');
	const part = i => (digits.length > i ? parseInt(digits.slice(i, i + 2), 16) / 255 : 1);
	return [part(0), part(2), part(4), part(6)];
}
const over = (a, b) => [0, 1, 2].map(i => a[i] * a[3] + b[i] * (1 - a[3])).concat(1);
const alpha = (c, a) => [c[0], c[1], c[2], a];
const mix = (a, b, share) => over(alpha(a, share), b);
function luminance(c) {
	const [r, g, b] = c.map(v => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
	return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function contrast(a, b) {
	const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p);
	return (x + 0.05) / (y + 0.05);
}
/** Moves a color towards another until it can be read on all of these. */
function readable(c, towards, backgrounds, wanted) {
	for (let share = 0; share <= 1; share += 0.05) {
		const moved = mix(towards, c, share);
		if (backgrounds.every(b => contrast(moved, b) >= wanted)) return moved;
	}
	return towards;
}

// What VS Code uses when a theme does not say: dark, light, high contrast dark, high contrast light.
const DEFAULTS = {
	'editor.background': ['#1E1E1E', '#FFFFFF', '#000000', '#FFFFFF'],
	'editor.foreground': ['#BBBBBB', '#333333', '#FFFFFF', '#292929'],
	'editor.selectionBackground': ['#264F78', '#ADD6FF', '#F3F518', '#0F4A85'],
	'editor.findMatchHighlightBackground': ['#EA5C0055', '#EA5C0055', '#F3851859', '#0F4A8559'],
	'editorCursor.foreground': ['#AEAFAD', '#000000', '#FFFFFF', '#0F4A85'],
	'editorLineNumber.foreground': ['#858585', '#237893', '#FFFFFF', '#292929'],
	'editorError.foreground': ['#F14C4C', '#E51400', '#F48771', '#B5200D'],
	'editorWarning.foreground': ['#CCA700', '#BF8803', '#FFD370', '#895503'],
	'editorInfo.foreground': ['#59A4F9', '#0063D3', '#59A4F9', '#0063D3'],
	'editorHint.foreground': ['#EEEEEEB3', '#6C6C6C', '#EEEEEEB3', '#292929'],
	'sideBar.background': ['#252526', '#F3F3F3', '#000000', '#FFFFFF'],
	'panel.border': ['#80808059', '#80808059', '#6FC3DF', '#0F4A85'],
	'button.background': ['#0E639C', '#007ACC', '#000000', '#0F4A85'],
	'button.foreground': ['#FFFFFF', '#FFFFFF', '#FFFFFF', '#FFFFFF'],
	'input.background': ['#3C3C3C', '#FFFFFF', '#000000', '#FFFFFF'],
	'list.hoverBackground': ['#2A2D2E', '#F0F0F0', '#FFFFFF1A', '#0F4A851A'],
	'textLink.foreground': ['#3794FF', '#006AB1', '#21A6FF', '#0F4A85'],
	'terminal.foreground': ['#CCCCCC', '#333333', '#FFFFFF', '#292929'],
	'terminal.ansiBlack': ['#000000', '#000000', '#000000', '#292929'],
	'terminal.ansiRed': ['#cd3131', '#cd3131', '#cd0000', '#cd3131'],
	'terminal.ansiGreen': ['#0DBC79', '#107C10', '#00cd00', '#136C13'],
	'terminal.ansiYellow': ['#e5e510', '#949800', '#cdcd00', '#949800'],
	'terminal.ansiBlue': ['#2472c8', '#0451a5', '#0000ee', '#0451a5'],
	'terminal.ansiMagenta': ['#bc3fbc', '#bc05bc', '#cd00cd', '#bc05bc'],
	'terminal.ansiCyan': ['#11a8cd', '#0598bc', '#00cdcd', '#0598bc'],
	'terminal.ansiWhite': ['#e5e5e5', '#555555', '#e5e5e5', '#555555'],
	'terminal.ansiBrightBlack': ['#666666', '#666666', '#7f7f7f', '#666666'],
	'terminal.ansiBrightRed': ['#f14c4c', '#f14c4c', '#ff0000', '#cd3131'],
	'terminal.ansiBrightGreen': ['#23d18b', '#14CE14', '#00ff00', '#00bc00'],
	'terminal.ansiBrightYellow': ['#f5f543', '#b5ba00', '#ffff00', '#b5ba00'],
	'terminal.ansiBrightBlue': ['#3b8eea', '#3b8eea', '#5c5cff', '#0451a5'],
	'terminal.ansiBrightMagenta': ['#d670d6', '#d670d6', '#ff00ff', '#bc05bc'],
	'terminal.ansiBrightCyan': ['#29b8db', '#29b8db', '#00ffff', '#0598bc'],
	'terminal.ansiBrightWhite': ['#e5e5e5', '#a5a5a5', '#ffffff', '#a5a5a5'],
};

// Every `syntax::Kind` in order, with the scopes it stands for, best first. A number asks for a rule
// with at least that many parts, because a more general one says nothing about this kind.
const KINDS = {
	Plain: [],
	Comment: ['comment.line'],
	String: ['string.quoted.double'],
	Escape: ['constant.character.escape', 'string.quoted.double'],
	Regex: ['string.regexp', 'string.quoted.double'],
	Number: ['constant.numeric.integer'],
	Constant: [['variable.other.constant', 3], 'constant.other', 'constant.language', ['support.constant', 1]],
	Keyword: ['keyword.control.flow'],
	Storage: ['storage.type.function', 'storage.modifier', 'keyword.control'],
	Function: ['entity.name.function', 'support.function'],
	Type: ['entity.name.type.class', 'entity.name.class', 'support.type', 'support.class'],
	Variable: ['variable.other.readwrite'],
	Tag: ['entity.name.tag'],
	Attribute: ['entity.other.attribute-name'],
	Heading: ['markup.heading', 'entity.name.section', 'entity.name.function'],
	Bold: ['markup.bold'],
	Italic: ['markup.italic'],
	Link: ['markup.underline.link'],
	Inserted: ['markup.inserted'],
	Deleted: ['markup.deleted'],
};

/** The color and style for a scope. The longest selector wins, and of equal ones the last. */
function lookup(tokens, scope, least = 1) {
	const best = {};
	for (const { scope: selectors = [], settings } of tokens) {
		const all = Array.isArray(selectors) ? selectors : selectors.split(',');
		for (const selector of all.map(s => s.trim()).filter(Boolean)) {
			if (scope !== selector && !scope.startsWith(`${selector}.`)) continue;
			const parts = selector.split('.').length;
			if (parts < least) continue;
			for (const key of ['foreground', 'fontStyle']) {
				if (settings[key] !== undefined && parts >= (best[key]?.parts ?? 0)) best[key] = { parts, value: settings[key] };
			}
		}
	}
	return best.foreground && { foreground: best.foreground.value, style: best.fontStyle?.value ?? '' };
}

function resolve({ label, id, uiTheme, path }) {
	const { colors, tokens } = load(path);
	const at = ['vs-dark', 'vs', 'hc-black', 'hc-light'].indexOf(uiTheme);
	const high = at >= 2;
	const own = key => (colors[key] ? color(colors[key]) : undefined);
	const get = key => own(key) ?? color(DEFAULTS[key][at]);
	const background = over(get('editor.background'), [0, 0, 0, 1]);
	const text = over(get('editor.foreground'), background);
	const panel = over(get('sideBar.background'), background);
	const solid = c => over(c, panel);
	const border = solid(own('sideBar.border') ?? own('panel.border') ?? own('contrastBorder') ?? get('panel.border'));
	const accent = readable(solid(get('textLink.foreground')), text, [panel, background], 3);
	const visible = (c, share) => (contrast(c, panel) < 1.06 ? mix(text, panel, share) : c);
	let selection = get('editor.selectionBackground');
	// High contrast themes also change the color of selected text, which this editor does not.
	if ([background, panel].some(b => contrast(text, over(selection, b)) < 3)) {
		selection = mix(accent, background, 0.4);
	}
	let button = solid(get('button.background'));
	// High contrast buttons only have a border there.
	if (contrast(button, panel) < 1.1) button = mix(accent, panel, 0.5);
	const buttonText = readable(over(get('button.foreground'), button), contrast(button, [1, 1, 1, 1]) > 4 ? [1, 1, 1, 1] : [0, 0, 0, 1], [button], 3);
	const buttonHover = own('button.hoverBackground') ? solid(own('button.hoverBackground')) : mix(buttonText, button, 0.12);
	const terminalBackground = over(own('terminal.background') ?? own('panel.background') ?? background, background);
	const ansi = ['Black', 'Red', 'Green', 'Yellow', 'Blue', 'Magenta', 'Cyan', 'White'];
	const terminal = [...ansi, ...ansi.map(c => `Bright${c}`)].map(c => over(get(`terminal.ansi${c}`), terminalBackground));

	const plain = tokens.findLast(t => !t.scope && t.settings?.foreground)?.settings.foreground;
	const syntax = Object.entries(KINDS).map(([kind, scopes]) => {
		for (const wanted of scopes) {
			const [scope, least] = [wanted].flat();
			const found = lookup(tokens, scope, least);
			if (found) {
				return [over(color(found.foreground), background), /\bbold\b/.test(found.style), /\bitalic\b/.test(found.style)];
			}
		}
		if (kind === 'Link') return [accent, false, false];
		return [own('editor.foreground') || !plain ? text : color(plain), false, false];
	});
	return {
		id, label, light: at % 2 === 1, high,
		background, panel, border, text,
		muted: readable(mix(text, panel, 0.6), text, [panel, background], high ? 6 : 3.5),
		selection,
		current_line: own('editor.lineHighlightBackground') ?? alpha(text, 0.05),
		cursor: over(get('editorCursor.foreground'), background),
		line_number: over(get('editorLineNumber.foreground'), background),
		button, button_text: buttonText, button_hover: buttonHover,
		error: solid(get('editorError.foreground')),
		warning: solid(get('editorWarning.foreground')),
		info: solid(get('editorInfo.foreground')),
		hint: solid(get('editorHint.foreground')),
		search_match: alpha(get('editor.findMatchHighlightBackground'), Math.min(get('editor.findMatchHighlightBackground')[3], 0.6)),
		hover: visible(solid(get('list.hoverBackground')), 0.1),
		hover_strong: mix(text, panel, 0.2),
		input: solid(get('input.background')),
		accent, syntax, terminal,
		terminal_background: terminalBackground,
		terminal_text: over(get('terminal.foreground'), terminalBackground),
	};
}

const themes = [];
for (const folder of git('ls-tree', '--name-only', 'HEAD', 'extensions/').split('\n').filter(f => f.includes('/theme-'))) {
	const names = read(`${folder}/package.nls.json`);
	for (const theme of read(`${folder}/package.json`).contributes.themes ?? []) {
		const label = names[theme.label.replaceAll('%', '')];
		themes.push(resolve({ ...theme, label, path: posix.join(folder, theme.path) }));
	}
}
const group = t => (t.high ? 2 : t.light ? 1 : 0);
themes.sort((a, b) => group(a) - group(b) || a.label.localeCompare(b.label));

const hex = c => `0x${c.map(v => Math.round(v * 255).toString(16).padStart(2, '0')).join('')}`;
const value = (key, v) => {
	if (key === 'syntax') return `[\n${v.map(([c, b, i]) => `Style { color: ${hex(c)}, bold: ${b}, italic: ${i} },`).join('\n')}\n]`;
	if (key === 'terminal') return `[${v.map(hex).join(', ')}]`;
	return Array.isArray(v) ? hex(v) : JSON.stringify(v);
};
const entries = themes.map(t => `Theme {\n${Object.entries(t).map(([k, v]) => `${k}: ${value(k, v)},`).join('\n')}\n},`);
const output = join(top, 'crates/app/src/themes.rs');
writeFileSync(output, `//! The color themes of VS Code. Generated by tools/themes/generate.mjs; do not edit.
//! See THEME_LICENSES.md for where they come from.

use crate::theme::{Style, Theme};

pub const THEMES: &[Theme] = &[
${entries.join('\n')}
];
`);
execFileSync('rustfmt', ['--edition', '2024', '--config-path', join(top, 'rustfmt.toml'), output]);
for (const t of themes) {
	const worst = t.syntax.map(s => contrast(s[0], t.background)).sort((a, b) => a - b)[0];
	const ui = [contrast(t.text, t.panel), contrast(t.muted, t.panel), contrast(t.button_text, t.button), contrast(t.text, over(t.selection, t.background))];
	console.log(t.label.padEnd(24), 'text/muted/button/selection', ui.map(v => v.toFixed(1)).join(' '), '| faintest syntax', worst.toFixed(1));
}
