# Build Plan: a fast, AI-native, VS Code-compatible editor in Rust

Written 22 December 2026. Facts marked **[checked]** were verified that day against source code or primary pages listed in section 15. Performance numbers are targets, not measurements.

## 1. Summary

Build a native Rust editor for Windows, macOS and Linux that runs existing VS Code extensions and is designed around working with LLMs.

Four decisions shape everything else:

1. **Reuse VS Code's own extension host; do not reimplement the `vscode` API.** The host is MIT-licensed TypeScript that runs on Node and talks to the UI over an RPC protocol. We write the other end of that protocol in Rust. Extensions then run against Microsoft's real API code.
2. **Everything on the typing path is Rust, with no JavaScript in it.** Text, rendering, input, search, files, terminal and git status are native. Node starts only when an extension needs it, and it can never block a keystroke.
3. **Use GPUI for the interface.** It became a standalone Apache-2.0 project in December 2026 and targets all three platforms. **[checked]**
4. **Treat AI agents as first-class editors of the text.** Every edit records its author, agents work in isolated overlays, and changes arrive with evidence that they work. This has to be in the core from the start, because it is hard to retrofit.

**The main bet:** writing code is no longer the slow part; checking it is. In Sonar's 2026 survey, 96% of developers did not fully trust AI code, but only 48% always verified it before committing. Sonar sells verification tools, so treat this as indicative. The editor that makes AI changes quick to trust or reject has a real advantage.

### What the original goals can and cannot mean

| Goal | Achievable version |
|---|---|
| "Supports VS Code extensions" | Most extensions from Open VSX or a `.vsix` file run unmodified. Microsoft's proprietary extensions are excluded by licence, not by technology (section 6.6). |
| "All features of VS Code" | Parity by tier (section 8). VS Code ships continuously, so the target is a pinned version that we advance on a schedule. |
| "Way faster" | Startup, typing, scrolling, search, large files and memory. An extension's own JavaScript runs at about the same speed as in VS Code; we stop it from slowing down the editor. |
| "Lightweight" | Small with no extensions running. Loading Node and heavy language servers costs memory in any editor. |

## 2. Principles

1. The UI thread never waits on disk, network, an extension, a language server or a model.
2. A performance regression fails the build, like a broken test.
3. Load on demand: no Node, webview engine or model until something needs it.
4. Any child process can crash without losing text or closing the window.
5. AI is optional, provider-neutral and inspectable. The editor works fully offline with AI off.
6. Users can bring VS Code settings, keybindings, themes and snippets unchanged.

## 3. Performance targets

Measure VS Code, Zed and Sublime Text on the same machines first, then adjust these. Published comparisons conflict too much to rely on.

| Metric | Target | How it is measured |
|---|---|---|
| Cold start to editable window | < 200 ms | Process start to first frame accepting input |
| Keypress to frame submitted | p50 < 4 ms, p99 < 8 ms | In-app trace, plus occasional camera or photodiode checks |
| Scrolling | 120 fps, no dropped frames on a 120 Hz display | Frame-time histogram on a 50k-line file |
| Idle memory, one folder, no extensions | < 150 MB | Resident memory across all our processes |
| Open a 1 GB log file | < 1 s to first view | Memory-mapped with lazy line indexing |
| Search in a Linux-kernel-sized tree | First results < 100 ms | Warm file cache |
| Typing p99 while an extension spins at 100% CPU | Unchanged within 1 ms | Hostile-extension test |
| Typing p99 with 4 agents running | Unchanged within 1 ms | Agent load test |

Reference hardware: one mid-range laptop per OS, plus one low-end machine with 8 GB of RAM.

## 4. Architecture

```
┌──────────────────────── Main process (Rust) ────────────────────────┐
│ UI (GPUI): editor, panels, palette, diff, terminal, agent views     │
│ Core: buffers, edit log, commands, settings, keymap, workspace      │
│ Services: files, search, git, LSP, DAP, tasks, terminal, AI         │
│ ExtHost bridge: Rust implementation of VS Code's MainThread side    │
└───┬──────────────┬──────────────┬──────────────┬──────────────┬─────┘
    │ socket RPC   │ stdio        │ stdio/ACP    │ shared tex   │ WASM
┌───┴────────┐ ┌───┴────────┐ ┌───┴────────┐ ┌───┴────────┐ ┌───┴────────┐
│ VS Code    │ │ Language   │ │ AI agents  │ │ Webview    │ │ Native     │
│ ext host   │ │ servers,   │ │ in OS      │ │ helper     │ │ extensions │
│ (Node)     │ │ debuggers  │ │ sandbox    │ │            │ │ (sandbox)  │
└────────────┘ └────────────┘ └────────────┘ └────────────┘ └────────────┘
```

**Threads:** the UI thread handles input, layout and painting only. A thread pool parses, searches and diffs. An async runtime handles I/O. Background work reads immutable buffer snapshots, so it never locks a buffer the user is typing in.

### Technology choices

| Area | Choice | Reason | Fallback |
|---|---|---|---|
| UI | `gpui` 0.3, pinned | Native on all three OSes, editor-grade text, AccessKit hooks, input-method interface | Own `wgpu` renderer behind our UI layer |
| Text storage | `ropey` behind our own trait | Mature, permissive, has UTF-16 indexing | Custom B-tree rope |
| Highlighting | TextMate grammars first, tree-sitter second | Extensions and themes ship TextMate grammars, so they are required for compatibility | None |
| Structural features | `tree-sitter` | Folding, selection, code maps, structural diff | LSP |
| Terminal | `alacritty_terminal` | Proven parser and grid, Apache-2.0 | None |
| Search | ripgrep's libraries, in-process | Avoids spawning a process | `rg` binary |
| Git | `gix` for reads, `git` CLI for writes | Fast status; writes respect the user's hooks and credentials | CLI only |
| Webviews | System webview through `wry` on macOS/Windows; CEF off-screen on Linux | `wry` child webviews on Linux are documented as X11-only (from search results, confirm in the spike) | CEF everywhere |
| Native extensions | WebAssembly components on `wasmtime` | Sandboxed and fast to start | None |
| Agents | Agent Client Protocol (ACP), plus MCP for tools | Existing agents plug in without custom adapters | Direct API adapter |
| Local state | SQLite | Sessions, history, provenance index | None |

**GPUI risks to plan for [checked]:** it is pre-1.0, breaking changes are expected, it has no minimum-Rust-version guarantee, some dependencies need manual patches, and Zed keeps merge rights. Pin a revision, keep all GPUI calls in our UI crates, and upgrade on purpose.

**Licence warning [checked]:** GPUI is Apache-2.0, but Zed's `editor` crate is GPL-3.0-or-later. Copying from it would make this project GPL. We write our own editor widget.

### Repository layout

```
crates/
  text/          rope, anchors, edit log, selections, undo
  syntax/        TextMate engine, tree-sitter, themes
  editor/        cursors, folding, wrapping, inlays, decorations
  ui/            GPUI components; the only layer that touches GPUI
  workbench/     windows, tabs, panels, palette, quick open
  config/        settings.json, keybindings.json, when-clauses, profiles
  project/       files, watching, search, workspace trust
  lang/          LSP client and provider merging
  debug/ terminal/ git/ tasks/ testing/
  exthost/       process control, RPC codec, MainThread services
  exthost-gen/   generates Rust types from the pinned VS Code source
  webview/       wry and CEF backends
  registry/      Open VSX client, .vsix install, signature checks
  wasm-ext/      native extension runtime
  ai/            providers, context, overlays, evidence, policy
  remote/        headless server and transport
  app/  cli/
vendor/vscode/   pinned upstream commit plus a small patch set
bench/  compat/  packaging/
```

## 5. Editor core

- **Text:** rope with cheap snapshots. Store UTF-8; index by byte, line and UTF-16, because both the `vscode` API and LSP default to UTF-16 positions.
- **Edit log:** every change is an operation with an ID, a parent version and an **author** (user, extension, formatter, or agent plus step). Undo, provenance, overlays and later collaboration all build on it.
- **Anchors:** positions that survive edits. Used for diagnostics, comments, review marks and agent targets.
- **Editing:** multi-cursor, column select, snippets with tab stops, auto-indent, bracket matching, linked editing, find and replace with regex.
- **Display pipeline:** folding → inlays → wrapping → decorations → visible lines. Each stage updates incrementally and only lays out what is visible.
- **Text quality:** ligatures, colour emoji, right-to-left text, fractional scaling, and input methods for Chinese, Japanese and Korean. Test each on every OS.
- **Large files:** above a size threshold, switch off wrapping, minimap and full parsing, and tell the user.
- **Safety:** atomic saves, unsaved-text journal, conflict prompts when the file changes on disk, encoding and line-ending preservation.
- **Accessibility:** screen reader support through AccessKit from the first editor milestone.

## 6. VS Code extension compatibility

This is the largest and riskiest part of the project.

### 6.1 Size of the surface [checked]

Measured on the VS Code `main` branch, version 1.152.0:

| Item | Count |
|---|---|
| Lines in the stable API file `vscode.d.ts` | 21,518 |
| Stable API namespaces | 15 |
| Proposed (unstable) API files | 193 |
| RPC methods the UI side must provide (`MainThread*`) | about 565, in 89 interfaces |
| RPC methods the UI side calls (`ExtHost*`) | about 489, in 82 interfaces |

Many belong to Copilot chat, GitHub or other features we can stub at first.

### 6.2 How it works

1. The extension host supports connecting over a named pipe or Unix socket, using the `VSCODE_EXTHOST_IPC_HOOK` variable. Electron is not required. **[checked]**
2. We build the host from the pinned MIT source, start it with a bundled Node, and give it a socket.
3. The host sends `Ready`; we reply with JSON init data (extensions, workspace, paths); it sends `Initialized`.
4. RPC messages then flow both ways, with 12 message types covering requests, cancellation, replies and binary buffers. **[checked]**

Details to get right:

- **Version lock:** in built versions the host exits if its commit differs from the UI's commit. **[checked]** Always ship the pair together.
- **Generated bindings:** `exthost-gen` reads `extHost.protocol.ts` at the pinned commit and produces Rust types, service traits and the numeric service IDs. Never write these by hand.
- **Unknown calls:** an unimplemented method returns a clear error and is recorded, so gaps show up as data.
- **Document sync:** batch edits to the host. If it falls behind, typing continues and stale results are dropped by version number.

### 6.3 Order of implementation

| Wave | Services | Unlocks |
|---|---|---|
| 1 | Commands, configuration, documents, editors, workspace, files, messages, output, storage, logging | Simple command extensions |
| 2 | Language features, diagnostics, decorations, status bar, quick pick, progress, bulk edits | ESLint, Prettier, rust-analyzer, clangd, Go |
| 3 | Tree views, source control, terminal, tasks, secrets, authentication, URIs | GitLens (partly), Docker, test runners |
| 4 | Webview panels and views, custom editors | GitLens (fully), previews, many AI extensions |
| 5 | Debug, testing, comments, timeline | Python, Java, CodeLLDB |
| 6 | Notebooks, kernels, renderers | Jupyter |
| 7 | Chat, language models, MCP | AI extensions, mapped onto our own AI layer |

### 6.4 Built-in extensions

VS Code's repository includes TypeScript, HTML, CSS, JSON, Markdown, Git, Emmet, npm and dozens of grammars and themes as ordinary extensions. **[checked]** Bundle these from source instead of rewriting them. Replace the hot ones (Git, JSON) with native versions later.

### 6.5 Keeping extensions from slowing the editor

- Start the host after the first frame, then activate extensions only on their declared events.
- Show per-extension CPU, memory and activation time. Offer one-click suspend.
- Optionally run a misbehaving extension in its own host.
- Set deadlines per provider: a slow completion source is skipped, not awaited.
- Restart the host after a crash without touching open buffers.

### 6.6 Registry and licensing [checked]

- **Do not use the Microsoft Marketplace.** Its terms limit offerings to Microsoft's own products and explicitly bar use with "Cursor, other forks of Visual Studio Code".
- **Use Open VSX** (25,740 extensions on the day of writing) plus manual `.vsix` install. Confirm its API usage terms and rate limits before launch, and plan a mirror.

| Extension | On Open VSX | Replacement |
|---|---|---|
| Python, debugpy, Jupyter, rust-analyzer, ESLint, Prettier, GitLens, Vim, clangd, Go, Java, CodeLLDB | Yes | Not needed |
| Pylance | No | basedpyright |
| Microsoft C/C++ | No | clangd plus CodeLLDB |
| Remote - SSH | No | Built-in remote support; Open Remote - SSH also exists |

Being listed shows availability, not that it runs here. Section 11 tests that.

### 6.7 Native extensions

Offer a second, optional system: WebAssembly components with declared permissions for files, network and processes. Aim it at formatters, linters, themes and language support where speed matters.

### 6.8 Updating VS Code compatibility

Move the pinned commit on a fixed schedule. Each update regenerates bindings, reports added or changed RPC methods, and reruns the compatibility suite. Keep local patches few and small, because every patch is paid for again at each update.

## 7. AI-native features: what makes it better than existing editors

Chat panels, tab completion, multi-file agents, MCP, bring-your-own agents and parallel worktrees already exist in Cursor, Zed or VS Code. They are the entry ticket, not the advantage. "How new" below is a judgement from public material, so recheck it before making marketing claims.

### 7.1 Entry ticket

- Inline completion and next-edit prediction, with a local-model option
- Inline "edit this" on a selection, with streaming diff
- Agent panel that hosts Claude Code, Codex and others through ACP where they support it
- MCP client; support for `AGENTS.md`, `CLAUDE.md` and similar rule files
- Several agents at once, each isolated
- Bring your own key, any provider, local models, no account needed

### 7.2 The headline features

**A. Changes that arrive with proof.** *How new: high as an integrated default.*
Each agent change carries an evidence card: does it compile, which tests ran, which changed lines those tests executed, new diagnostics, and before/after output. The editor collects this itself; the agent's claim that "tests pass" does not count. Changed lines that no test ran are marked in the gutter.

**B. Review by meaning and risk, not by file order.** *How new: medium to high.*
A 40-file change is grouped by intent. Mechanical edits that the editor can verify, such as a pure rename, collapse to one line. Changes to public APIs, authentication, money, concurrency, deletions and dependencies come first. Review state is saved per hunk, so the user can stop and resume, and only sees again what changed.

**C. Shadow workspaces.** *How new: medium; worktrees exist, live overlays are less common.*
Agents edit a copy-on-write overlay in memory, with its own diagnostics. Nothing touches the user's files until accepted. This is lighter than a worktree, so the editor can try several approaches and compare them by evidence. Fall back to a real worktree when a build needs files on disk.

**D. Undo by intent.** *How new: high.*
"Undo what the agent did to error handling, keep everything after it." The edit log knows which step made each change, so one step can be reversed while later edits stay. Overlapping changes are shown as a conflict, never guessed.

**E. Agents that use the editor's real knowledge.** *How new: medium.*
Expose rename, find references, call hierarchy, types, diagnostics, test runs and the debugger as tools. A rename through the language server is exact and costs few tokens; the same rename by text editing is neither. Publish these tools as an MCP server so outside agents benefit too.

**F. Runtime-aware debugging.** *How new: medium to high.*
The agent can set breakpoints, run a failing test, read actual values and explain the cause from evidence. The user can ask "why is this null?" on a paused line and get the chain of assignments.

**G. One edit becomes a reusable transformation.** *How new: high.*
Show one example or describe a change. The model writes a small deterministic codemod, the editor previews it on every match, and then runs it without the model. Five hundred files cost about the same tokens as three, and the result is repeatable.

### 7.3 Trust, control and cost

**H. Context inspector.** See exactly what will be sent: files, tokens, estimated cost and what is cached. Pin, remove or replace any item. Saved per request for later audit.

**I. Real sandboxing.** Each agent runs under OS-level limits on files, network and processes. Permissions are plain and scoped, such as "may run `cargo test` in this folder". Text from web pages, issues and dependencies is marked untrusted; once an agent has read it, outbound network or credential access needs approval. This limits prompt-injection damage but does not eliminate it.

**J. Secret protection.** Known key formats, `.env` files and user-defined patterns are blocked from context before anything leaves the machine.

**K. Budgets and routing.** Set limits per task, day or project. Send small jobs to a local or cheap model and hard ones to a stronger model, and show which was used and why.

**L. Provenance.** For any line: who or what wrote it, from which request, with which evidence, and who approved it. Zed's Delta already links conversations to edits, so ours should stand out by using an open format stored with Git and by including evidence. Redact prompts before sharing.

### 7.4 Helping people understand the code

**M. Guided tour of a change.** A short ordered walk through the important parts, linked to live code, so the user understands what they approve.

**N. Living specs.** Keep intent in Markdown next to the code, linked to the symbols and tests that implement it. The editor flags sections whose code changed but whose text did not.

**O. Project memory the user owns.** When the user repeatedly corrects the same thing, the editor proposes a rule in a plain, versioned file. Nothing is remembered silently.

**P. Review debt view.** Show accepted code that nobody has read, by folder and age, so it can be worked down.

**Q. Idle-time helpers.** Within a budget, prepare fixes for flaky tests, stale dependencies or failing CI. They arrive as reviewable proposals and never as automatic commits.

### 7.5 Priority

| Order | Features | Why |
|---|---|---|
| Build into the core first | Author-tagged edit log, overlays, anchors | Everything else depends on them |
| First public release | Entry ticket, A, B (basic grouping), E, H, I, J | Delivers the main bet: changes you can trust quickly |
| Next | C with several candidates, D, G, K, L | Strong differences, need a stable base |
| Later | F, M, N, O, P, Q | Valuable, depend on evidence and provenance data |

If only three can be done well, choose **A, B and E**.

### 7.6 AI engineering

```
request → context builder → secret filter → policy → router → provider or ACP agent
                                                                    ↓
user ← review view ← evidence runner ← overlay ← tool calls (LSP, tests, debugger)
```

- **Provider trait:** streaming, tool calls, cancellation, token usage and errors. Read model names from configuration, never hard-code them.
- **Prompt caching:** keep stable content first (tools, instructions, repository map) and changing content last. Show the cache hit rate in the inspector.
- **Context:** combine symbol graph, open files, recent edits, diagnostics and text search. Add embeddings only if evaluations show a gain.
- **Conflicts:** agent edits target anchors plus a base version. If the user changed that region, the edit is rebased or flagged.
- **Evaluation:** maintain a set of real tasks. Track accept rate, edits undone soon after acceptance, review time, cost and wrong-evidence rate. A prompt or model change ships only if these hold.
- **Isolation:** AI work runs at low priority and can be cancelled immediately.

## 8. Feature parity with VS Code

| Tier | Features |
|---|---|
| **1. Daily use** | Explorer, tabs, splits, command palette, quick open, search and replace, settings, keybindings, themes, icons, snippets, terminal, git changes and diff, LSP, extension manager, session restore, auto-update |
| **2. Full development** | Debugging, tasks, test explorer, problems, outline, breadcrumbs, minimap, sticky scroll, merge editor, blame, multi-root workspaces, profiles, workspace trust, local history, webviews, custom editors |
| **3. Extended** | Remote SSH, WSL, containers, notebooks, port forwarding, settings sync, localisation, multiple windows, command-line parity (`--wait`, `--diff`, `--goto`) |
| **4. Decide later** | Live collaboration, browser version, public tunnels, speech |

Keep a parity checklist generated from VS Code's command and settings lists. Mark each entry as native, provided by an extension, planned, or rejected with a reason.

**Settings:** read VS Code's `settings.json`, `keybindings.json`, snippets and themes directly. Unsupported keys show a note instead of being ignored silently.

### Other non-AI advantages

- Per-extension performance and permission controls
- Structural search and replace based on syntax trees
- Fast handling of very large files
- Remote development with local typing speed, using a small Rust server
- Persistent terminals and sessions across restarts
- Built-in, exportable performance trace for bug reports

## 9. Platforms

| | Windows | macOS | Linux |
|---|---|---|---|
| Architectures | x64, ARM64 | Apple Silicon, Intel | x64, ARM64 |
| Packages | Installer, winget, portable zip | Signed and notarised DMG, Homebrew | deb, rpm, tarball, AppImage, Flatpak |
| Watch for | ConPTY behaviour, long paths, antivirus delay, WSL | Notarising the bundled Node, Option-key input | Wayland and X11, input methods, GPU drivers, file-watch limits |

Flatpak's sandbox conflicts with toolchains and terminals, so treat it as secondary. Provide a software-rendering fallback for virtual machines and broken drivers. Test all three systems from the first commit.

## 10. Security

- Untrusted workspaces open in restricted mode: no tasks, extensions limited, no agent execution.
- VS Code extensions have full user access, as they do in VS Code. Say so plainly, verify signatures where the registry provides them, and support allowlists and version pinning.
- Webviews get a strict origin, a content policy and no direct access to the core.
- Secrets live in the OS keychain.
- Updates are signed and can be rolled back. Dependencies are audited in CI, and each release has a software bill of materials.
- Telemetry is off unless the user opts in, with the data viewable first.
- Commission an external review before 1.0, focusing on agents, webviews and updates.

## 11. Testing

- **Core:** property tests comparing the rope and undo against a simple string model; fuzz the RPC codec, TextMate engine and file loading.
- **Editor:** golden-image tests per OS, plus scripted input tests.
- **Performance:** run section 3 on dedicated machines, since shared CI runners are too noisy. Fail on a statistically significant regression.
- **Extensions:** run VS Code's own API tests (`vscode-api-tests`, in the repository) against our bridge. Then install the 100 most-used Open VSX extensions, activate each and run a scripted scenario. Publish the results.
- **Failure:** kill the host, language server, agent and webview at random. No text may be lost.
- **AI:** replay recorded model responses in CI, run live evaluations on a schedule, and keep a suite of prompt-injection attacks.

## 12. Roadmap

Phases are ordered by risk. Sizes are relative (S, M, L, XL). Calendar dates are left out because they depend on team size, which is not decided yet. Phases 3 and 4 can overlap.

### Phase 0: prove the risky parts (M)

Throwaway prototypes, each with a pass condition:

| Spike | Pass condition | If it fails |
|---|---|---|
| Extension host with Rust over a socket | A sample extension registers a command and shows a message; then ESLint reports a diagnostic | Reconsider the project's scope: this is the foundation |
| GPUI editor surface | 50k-line file meets latency and scroll targets on all three OSes, and Japanese input works | Own `wgpu` renderer |
| Webview inside a GPUI window | An interactive page resizes and takes focus correctly on Windows, macOS, X11 and Wayland | CEF everywhere, or separate windows |
| Agent overlay | An agent edits an overlay with live diagnostics; accept and undo-by-step work | Fall back to worktrees |
| Baseline benchmarks | Repeatable numbers for VS Code, Zed and Sublime Text | Fix the method first |

**Exit:** a written go or no-go decision for each.

### Phase 1: a solid text editor (L)

Text core with authored edit log, editor widget, TextMate highlighting, themes, files, tabs, splits, palette, quick open, search, settings, keybindings, session restore, basic accessibility, CI and packages on three OSes.
**Exit:** the team edits this project in it daily, performance targets hold, and no text is lost under crash testing.

### Phase 2: a developer's editor (L)

LSP, terminal, git changes and diff, tasks, problems, outline, snippets, native JSON and Markdown basics.
**Exit:** Rust, TypeScript and Python projects are comfortable without the extension host.

### Phase 3: VS Code extensions (XL)

Binding generator, waves 1 to 4, bundled extensions, Open VSX client, extension manager, profiler, webviews.
**Exit:** at least 70 of the top 100 Open VSX extensions pass their scenario, and the hostile-extension latency test passes.

### Phase 4: AI core (L)

Provider layer, ACP and MCP, inline completion and editing, agent panel, overlays, evidence cards (A), grouped review (B), semantic tools (E), context inspector (H), sandbox (I), secret filter (J).
**Exit:** in a small user study, people review agent changes faster than in their current editor and miss no more planted bugs.

### Public beta

Signed builds, auto-update, crash reports by opt-in, migration from VS Code, documentation and a public compatibility list.

### Phase 5: full development parity (XL)

Debugging, testing, waves 5 and 6, notebooks, merge editor, profiles, remote SSH, WSL and containers.
**Exit:** at least 90 of the top 100 extensions pass; tiers 1 and 2 are complete.

### Phase 6: lead on AI (L)

Undo by intent, competing candidates, codemods, budgets and routing, provenance, runtime debugging, tours, living specs.
**Exit:** each feature shows a measured benefit or is removed.

### 1.0

Security review done, stable WebAssembly extension API, accessibility audit, documented support policy.

## 13. Risks

| Risk | Likelihood | Impact | Response |
|---|---|---|---|
| VS Code's internal protocol changes often | Certain | High | Pinned commit, generated bindings, scheduled updates |
| Scope grows without end | High | High | Tiers, exit conditions, public "not planned" list |
| Webviews behave differently per OS | High | High | Early spike, CEF fallback |
| GPUI breaks or changes direction | Medium | High | Pin, isolate in UI crates, be ready to fork (licence allows it) |
| Popular extensions need Microsoft-only parts | High | Medium | Open replacements, honest compatibility list |
| Extensions use proposed APIs | Medium | Medium | Support by demand, using recorded missing calls |
| Competitors ship the same AI features | High | Medium | Focus on evidence and review quality; use open formats |
| Agent causes damage or leaks data | Medium | Critical | Sandbox, overlays, secret filter, approvals |
| Memory exceeds the "lightweight" promise | Medium | Medium | Lazy processes, visible per-process cost |

## 14. Next steps

1. Decide the open questions below.
2. Set up the Cargo workspace with CI on three OSes.
3. Run the extension-host spike first. It decides whether the main promise is possible.
4. Run the GPUI and webview spikes next.
5. Record baseline benchmarks.

The current development machine has about 8 GB of RAM, mostly in use when checked. A project this size compiles heavily: use a fast linker, small crates and limited parallel jobs, and expect to need CI or a larger machine for release and CEF builds.

### Open questions

| Question | Suggested default |
|---|---|
| Who builds it: one person, a team, or a community? | If solo, stop at Phase 3 waves 1 and 2 plus AI features A, B and E, then reassess |
| Licence? | Apache-2.0 for the editor |
| Business model? | Free editor; optional paid hosting or team features later |
| Name? | Choose after a trademark check; avoid "VS Code" in the name |

### An alternative worth considering

Contributing to or forking Zed would skip most of Phases 1 and 2. The costs are GPL obligations and an architecture not designed for VS Code extensions. If the AI review features matter more than extension compatibility, this is the faster way to test them.

## 15. Sources

Read directly:

- VS Code source, MIT: [`extHost.protocol.ts`](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/api/common/extHost.protocol.ts), [`extensionHostProcess.ts`](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/api/node/extensionHostProcess.ts), [`rpcProtocol.ts`](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/services/extensions/common/rpcProtocol.ts), [`vscode.d.ts`](https://github.com/microsoft/vscode/blob/main/src/vscode-dts/vscode.d.ts)
- [GPUI moves to its own repository](https://zed.dev/blog/gpui-own-repository) and [GPUI 0.3.0 documentation](https://docs.rs/gpui/0.3.0/)
- [Marketplace terms of use](https://www-1.nuget.org/policies/Terms)
- [Open VSX](https://github.com/eclipse/openvsx) and its [public API](https://open-vsx.org)
- [VSCodium extension notes](https://github.com/VSCodium/vscodium/blob/master/docs/extensions.md)

Seen through search summaries only; confirm before relying on them:

- [wry documentation](https://docs.rs/crate/wry/0.56.0/source/README.md) and [CEF bindings for Rust](https://github.com/tauri-apps/cef-rs)
- [Agent Client Protocol clients](https://agentclientprotocol.com/overview/clients)
- [Zed DeltaDB](https://zed.dev/blog/introducing-deltadb)
- [Sonar survey: trust gap](https://www.sonarsource.com/blog/ai-coding-trust-gap/), [verification figures](https://community.sonarsource.com/t/results-from-the-2026-state-of-code-developer-survey-are-here/172502) and [The Register's coverage](https://www.theregister.com/2026/01/09/devs_ai_code/)
- [Prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching)
