// Replaces the native @vscode/spdlog module, which would need compiling for every platform.
// Extension output channels and logs are written through this.
import { createWriteStream, mkdirSync } from 'node:fs';
import { dirname } from 'node:path';

const names = ['trace', 'debug', 'info', 'warning', 'error', 'critical', 'off'];

class Logger {
	constructor(file) {
		mkdirSync(dirname(file), { recursive: true });
		this.stream = createWriteStream(file, { flags: 'a' });
		this.stream.on('error', () => { }); // A full disk must not take extensions down.
		this.level = 2;
		this.raw = false;
		names.slice(0, 6).forEach((name, level) => {
			this[name === 'warning' ? 'warn' : name] = message => this.write(level, message);
		});
	}
	write(level, message) {
		if (level >= this.level) {
			this.stream.write(this.raw ? message : `${new Date().toISOString()} [${names[level]}] ${message}\n`);
		}
	}
	getLevel() { return this.level; }
	setLevel(level) { this.level = level; }
	clearFormatters() { this.raw = true; }
	setPattern() { }
	flush() { }
	drop() { this.stream.end(); }
}

export function setFlushOn() { }
export async function createAsyncRotatingLogger(_name, file) { return new Logger(file); }
export async function createRotatingLogger(_name, file) { return new Logger(file); }
