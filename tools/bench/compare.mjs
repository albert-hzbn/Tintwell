// Compares this editor with an installed VS Code on this computer (Linux only).
//
//   node tools/bench/compare.mjs [RUNS]
//
// VS Code runs with a temporary profile and without extensions, so your own settings are neither
// used nor changed. The files are plain text, for which neither starts language tools, and memory is
// measured after 40 seconds, because VS Code needs a while to settle.
// Set VSCODE to the path of its program if it is not /usr/share/code/code.
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const runs = Number(process.argv[2] ?? 7);
const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const ours = join(root, 'target/dist/texteditor');
const vscode = process.env.VSCODE ?? '/usr/share/code/code';
const folder = mkdtempSync(join(tmpdir(), 'editor-bench-'));
const PORT = 9339;
const SETTLE = 40_000;
const running = new Set();
const sleep = ms => new Promise(done => setTimeout(done, ms));
const env = { ...process.env, XDG_DATA_HOME: join(folder, 'data'), TEXTEDITOR_TRACE: '1' };
for (const name of Object.keys(env)) if (/^(VSCODE|ELECTRON)_/.test(name)) delete env[name];

const line = i => `const value${i} = compute(${i}, "some text"); // line ${i}\n`;
const lines = n => Array.from({ length: n }, (_, i) => line(i)).join('');
const files = { 'small file': lines(100), '50,000 lines (3 MB)': lines(50_000), '100 MB': lines(1_600_000) };
for (const [i, name] of Object.keys(files).entries()) {
    const path = join(folder, `file${i}.txt`);
    writeFileSync(path, files[name]);
    files[name] = path;
}

const profile = join(folder, 'profile');
mkdirSync(join(profile, 'User'), { recursive: true });
writeFileSync(join(profile, 'User/settings.json'), JSON.stringify({
    'security.workspace.trust.enabled': false, 'workbench.startupEditor': 'none', 'update.mode': 'none',
    'telemetry.telemetryLevel': 'off', 'extensions.autoCheckUpdates': false, 'window.restoreWindows': 'none',
    'files.hotExit': 'off',
}));

function tree(pid) {
    try {
        const tasks = readdirSync(`/proc/${pid}/task`);
        const read = t => readFileSync(`/proc/${pid}/task/${t}/children`, 'utf8').trim();
        const children = tasks.flatMap(t => read(t).split(' ').filter(Boolean));
        return [pid, ...children.flatMap(c => tree(Number(c)))];
    } catch { return []; }
}
// Memory shared between processes is divided among them, so the sum is right.
function megabytes(pid) {
    return tree(pid).reduce((sum, p) => {
        try { return sum + Number(/^Pss:\s+(\d+)/m.exec(readFileSync(`/proc/${p}/smaps_rollup`, 'utf8'))[1]) / 1024; }
        catch { return sum; }
    }, 0);
}
async function stop(child, page) {
    running.delete(child);
    const all = tree(child.pid);
    // VS Code needs to close properly, or the next start repairs its profile.
    if (page) page.call('Browser.close').catch(() => {});
    else child.kill('SIGTERM');
    for (let i = 0; i < 100 && all.some(p => tree(p).length); i++) await sleep(100);
    for (const p of all) if (tree(p).length) try { process.kill(p, 'SIGKILL'); } catch {}
    await sleep(500);
}

async function runOurs(file, args = ['--no-extensions']) {
    const start = performance.now();
    const child = spawn(ours, [file, ...args], { env, stdio: ['ignore', 'ignore', 'pipe'] });
    running.add(child);
    await new Promise((done, fail) => {
        child.stderr.on('data', d => String(d).includes('first frame') && done());
        child.on('exit', code => fail(new Error(`our editor exited with ${code}`)));
    });
    const shown = performance.now() - start;
    child.removeAllListeners('exit');
    return { child, shown };
}

class Page {
    static async connect(deadline) {
        while (performance.now() < deadline) {
            try {
                const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
                const target = targets.find(t => t.type === 'page' && t.url.includes('workbench'));
                if (target) {
                    const page = new Page();
                    page.socket = new WebSocket(target.webSocketDebuggerUrl);
                    page.waiting = new Map();
                    page.next = 0;
                    page.socket.onmessage = m => {
                        const { id, result } = JSON.parse(m.data);
                        page.waiting.get(id)?.(result);
                        page.waiting.delete(id);
                    };
                    await new Promise((done, fail) => { page.socket.onopen = done; page.socket.onerror = fail; });
                    return page;
                }
            } catch {}
            await sleep(5);
        }
        throw new Error('VS Code did not open a window');
    }
    call(method, params = {}) {
        const id = ++this.next;
        this.socket.send(JSON.stringify({ id, method, params }));
        return new Promise((done, fail) => {
            const timer = setTimeout(() => fail(new Error(`VS Code did not answer ${method}`)), 30_000);
            this.waiting.set(id, result => { clearTimeout(timer); done(result); });
        });
    }
    async eval(expression) {
        return (await this.call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }))?.result?.value;
    }
}

async function runCode(file) {
    const start = performance.now();
    const args = [`--user-data-dir=${profile}`, `--extensions-dir=${join(folder, 'extensions')}`,
        '--disable-extensions', '--skip-welcome', '--skip-release-notes', '--disable-workspace-trust',
        '--password-store=basic', `--remote-debugging-port=${PORT}`, '--new-window', file];
    const child = spawn(vscode, args, { env, stdio: 'ignore' });
    running.add(child);
    const deadline = start + 60_000;
    const page = await Page.connect(deadline);
    // The text is there, and a frame with it has been made.
    const shows = `(() => { const l = document.querySelector('.monaco-editor .view-line');
        return !!l && l.textContent.includes('compute'); })()`;
    while (!await page.eval(shows)) {
        if (performance.now() > deadline) {
            const seen = await page.eval('document.body.innerText.slice(0, 1500)');
            throw new Error(`VS Code did not show the file, but: ${seen}`);
        }
        await sleep(5);
    }
    await page.eval('new Promise(done => requestAnimationFrame(() => setTimeout(done)))');
    return { child, page, shown: performance.now() - start };
}

const quantile = (values, q) => [...values].sort((a, b) => a - b)[Math.min(values.length - 1, Math.floor(values.length * q))];
const show = (values, digits = 0) => `${quantile(values, 0.5).toFixed(digits)} (${Math.min(...values).toFixed(digits)}–${Math.max(...values).toFixed(digits)})`;

// The time the window's main thread works for one typed letter: input, text, layout and painting.
async function typing(page) {
    await page.call('Performance.enable');
    const busy = async () => (await page.call('Performance.getMetrics')).metrics.find(m => m.name === 'TaskDuration').value * 1000;
    const key = async () => {
        await page.call('Input.dispatchKeyEvent', { type: 'keyDown', key: 'x', code: 'KeyX', text: 'x', windowsVirtualKeyCode: 88 });
        await page.call('Input.dispatchKeyEvent', { type: 'keyUp', key: 'x', code: 'KeyX', windowsVirtualKeyCode: 88 });
    };
    // The window may not be in front, in which case it would ignore keys.
    await page.call('Emulation.setFocusEmulationEnabled', { enabled: true });
    const at = await page.eval(`(() => { const r = document.querySelector('.monaco-editor .view-line').getBoundingClientRect();
        return { x: r.left + 2, y: r.top + r.height / 2 }; })()`);
    for (const type of ['mousePressed', 'mouseReleased'])
        await page.call('Input.dispatchMouseEvent', { type, ...at, button: 'left', clickCount: 1 });
    await page.eval(`
        window.waits = [];
        document.addEventListener('keydown', () => {
            const start = performance.now();
            requestAnimationFrame(() => { const c = new MessageChannel(); c.port1.onmessage = () => waits.push(performance.now() - start); c.port2.postMessage(0); });
        }, true);`);
    const measure = async (count, act) => {
        const costs = [];
        for (let i = 0; i < count; i++) {
            const before = await busy();
            await act();
            await sleep(60);
            costs.push(await busy() - before);
        }
        return costs;
    };
    await measure(50, key);
    const idle = quantile(await measure(50, async () => {}), 0.5);
    await page.eval('waits.length = 0');
    const costs = (await measure(200, key)).map(c => c - idle);
    const text = await page.eval(`document.querySelector('.monaco-editor .view-line').textContent`);
    if (!text.startsWith('x'.repeat(200))) throw new Error(`the typed text did not arrive: ${text.slice(0, 40)}`);
    return { costs, waits: await page.eval('waits') };
}

try {
    console.log(`Median (range) of ${runs} runs. Columns: this editor, VS Code.`);
    const table = { push: (...rows) => rows.forEach(row => console.log(row.join(' | '))) };
    for (const [name, file] of Object.entries(files).filter(([n]) => n.includes(process.env.ONLY ?? ''))) {
        const [a, b] = [[], []];
        let mineMemory, codeMemory;
        for (let i = 0; i <= runs; i++) {
            const mine = await runOurs(file);
            await sleep(i === runs ? SETTLE : 1000);
            if (i) a.push(mine.shown);
            mineMemory = megabytes(mine.child.pid);
            await stop(mine.child);
            let code;
            for (let attempt = 1; !code; attempt++) {
                try { code = await runCode(file); } catch (error) {
                    console.log(`VS Code start failed and was repeated: ${error.message}`);
                    for (const child of running) await stop(child);
                    if (attempt === 3) throw error;
                }
            }
            await sleep(i === runs ? SETTLE : 3000);
            // The first run fills the disk cache and VS Code's own caches, and is not counted.
            if (i) b.push(code.shown);
            codeMemory = megabytes(code.child.pid);
            if (i === runs && name.startsWith('50')) {
                const { costs, waits } = await typing(code.page);
                table.push(['VS Code: main thread per typed letter, ms', `median ${quantile(costs, .5).toFixed(2)}`, `99% ${quantile(costs, .99).toFixed(2)}`]);
                table.push(['VS Code: key to finished frame, ms', `median ${quantile(waits, .5).toFixed(2)}`, `99% ${quantile(waits, .99).toFixed(2)}`]);
            }
            await stop(code.child, code.page);
            code.page.socket.close();
        }
        table.push([`Text visible, ${name}, ms`, show(a), show(b)], [`Memory, ${name}, MB`, mineMemory.toFixed(), codeMemory.toFixed()]);
        console.error(`${name} done`);
    }
    const [withHost, settled] = [[], []];
    for (let i = 0; i <= runs; i++) {
        const mine = await runOurs(files['small file'], []);
        await sleep(i === runs ? SETTLE : 1000);
        if (i) withHost.push(mine.shown);
        if (i === runs) settled.push(megabytes(mine.child.pid));
        await stop(mine.child);
    }
    table.push(['With our extension host: text visible, small file, ms', show(withHost)], ['With our extension host: memory, MB', settled[0].toFixed()]);
} finally {
    for (const child of running) await stop(child);
    rmSync(folder, { recursive: true, force: true, maxRetries: 5 });
}
