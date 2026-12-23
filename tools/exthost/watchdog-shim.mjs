// Replaces the native @vscode/native-watchdog module. If the editor dies while an extension keeps
// the main thread busy, nothing on that thread can notice, so a worker does.
import { Worker } from 'node:worker_threads';

const watch = `
	const { workerData } = require('node:worker_threads');
	setInterval(() => {
		try {
			process.kill(workerData.parent, 0);
		} catch (e) {
			if (e.code !== 'EPERM') { // EPERM means it exists.
				// Leave time for a normal shutdown first.
				setTimeout(() => process.kill(workerData.self, 'SIGKILL'), 6000);
			}
		}
	}, 1000);
`;

export function start(parent) {
	new Worker(watch, { eval: true, workerData: { parent, self: process.pid } }).unref();
}
