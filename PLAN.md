# Plan: a fast, AI-native editor in Rust

Written 22 December 2026 and revised on 23 December 2026. [STATUS.md](STATUS.md) says what works and what was measured;
this file says where it goes and why. Facts marked **[checked]** were verified when the plan was written, against
source code or the pages in section 15. Performance numbers are targets unless they say otherwise.

**What changed since the first version:** the editor was going to run VS Code extensions. A prototype did, but their host
needs Node, was slow to start and doubled the memory, so it was removed. The editor has its own extensions instead.
Looking and feeling like VS Code stays a goal. It is now called Tintwell.

## 1. Summary

A native editor for Linux, macOS and Windows that starts at once, stays out of the way, shows the files that scientists
and engineers work with, also on other computers, and is designed around working with language models.

Four decisions shape everything else:

1. **Everything is native.** Text, drawing, input, files, terminal and SSH are Rust. There is no JavaScript runtime.
2. **Features that not everybody needs are extensions:** separate native programs that run only while a file needs them.
3. **GPUI draws the window.** It is Apache-2.0, and made for all three systems. **[checked]**
4. **Models are authors of the text like people.** Every edit records who made it, models work in overlays, and one step
   can be undone while later ones stay. This is in the core because it is hard to add later.

**The main bet:** writing code is no longer the slow part; checking it is. In Sonar's 2026 survey, 96% of developers did not
fully trust AI code, but only 48% always verified it before committing. Sonar sells verification tools, so treat this as
indicative. An editor that makes AI changes quick to trust or reject has a real advantage.

## 2. Principles

1. The user interface never waits for a disk, a network, an extension or a model.
2. Load on demand: what is not used costs nothing.
3. Any other program can crash without losing text or closing the window.
4. AI is optional, works with any provider, and can be looked into. The editor works fully offline without it.
5. Names of settings, shortcuts and themes are those of VS Code where it has the same.
6. The code is easy to change, for people and for language models: short files with one topic, one test kit, and
   guides that a test keeps honest. [AGENTS.md](AGENTS.md) has the rules.

## 3. Performance targets

| Metric | Target | Now, on one Linux laptop |
|---|---|---|
| Start until text is visible | < 200 ms | 166 ms with 100 lines, 135 ms with 50,000, before colors were added |
| Work per typed letter | p50 < 4 ms, p99 < 8 ms | 0.4 ms and 1.3 ms without a display. Until the screen shows it: not measured |
| Scrolling | 120 pictures a second | Not measured |
| Memory, one text, no extensions | < 150 MB | 108 MB |
| Open a 1 GB log file | < 1 s to first view | Not measured. 100 MB take 337 ms |
| Open a small file on a host | One round trip | 74 ms with a round trip of 50 ms |
| Search in a tree as large as Linux | First results < 100 ms | There is no search yet |
| Typing while an extension is busy | Unchanged within 1 ms | Not measured |

Still missing: a check that fails when the editor gets slower. Shared CI computers are too noisy for that, so it needs a
machine of its own.

## 4. Architecture

[docs/architecture.md](docs/architecture.md) describes what is there, and [docs/modules.md](docs/modules.md) lists every file.
The choices behind it:

| Area | Choice | Reason |
|---|---|---|
| Window | `gpui` 0.3, one exact version | Native on all three systems, good text, input methods |
| Text | `ropey` with an edit log of our own | Mature, permissive, counts UTF-16 |
| Colors | `syntect` with TextMate grammars | Many languages, and themes of VS Code fit |
| Terminal | `alacritty_terminal` | Proven, Apache-2.0 |
| SSH | The system's `ssh` | The user's configuration, keys and jump hosts just work |
| Extensions | Native programs, JSON and bytes over pipes | Any language, no cost while unused, a crash harms nothing |
| Things in space | A renderer of our own on the processor | Works without a graphics card, and on every system the same |

Planned: ripgrep's libraries for search, `gix` for reading and the `git` command for writing in Git, a client for
language servers, `tree-sitter` for structure, and the Agent Client Protocol for agents.

**Risks of GPUI [checked]:** it is before 1.0, breaks its API, and Zed decides what goes in. So it is used only in
`crates/app` and `crates/testing`, and upgraded on purpose.

**Licenses [checked]:** GPUI is Apache-2.0, but Zed's `editor` crate is GPL-3.0-or-later. Copying from it would make this
project GPL, so the editor widget is our own.

## 5. Editor core

Done: rope and snapshots, edit log with authors, anchors, overlays, several cursors, find and replace with regular
expressions, atomic saving, questions about conflicts, line endings and byte order marks, input methods, large files.

To do, about in this order:

1. Word wrap.
2. Folding, sticky lines and a minimap, each only for what is on screen.
3. Snippets, and changing pairs together.
4. Keeping unsaved text over a crash, and opening what was open before.
5. Other encodings than UTF-8.
6. Screen readers.

## 6. Extensions

An extension is a folder with a manifest and a native program. Goals, in order: no cost while unused, no harm
when one fails, and simple to add, remove and write. [docs/extensions.md](docs/extensions.md) says how to write one, and
`tools/extensions/new.sh` starts one.

- **Done:** adding, removing and updating; showing files as pages, pictures, videos, things in space, forms and notebooks;
  previews beside texts; files on SSH hosts. Seven come with the editor: PDF Reader, Image Viewer, Video Player, Structure
  Viewer, VASP Input, Mesh Viewer and Jupyter Notebook.
- **Next, by demand:** tables, commands, formatters, themes and grammars, and problems and completions from language servers.
- **For simulations:** volume drawing and streamlines in the Mesh Viewer; charge densities, bands and densities of states;
  input for Quantum ESPRESSO with the same forms as for VASP; following a calculation that runs on a host.
- **Before others publish extensions:** say what an extension may do and confine it to that, sign it, and
  provide a list to find it in. WebAssembly is an option for those that need no native code.

## 7. AI-native features: what makes it better than existing editors

Chat panels, tab completion, multi-file agents, MCP, bring-your-own agents and parallel worktrees already exist in Cursor, Zed or VS Code. They are the entry ticket, not the advantage. "How new" below is a judgement from public material, so recheck it before making marketing claims.

**Where this stands:** a chat panel, edits in the text with Keep and Undo, local and hosted models, and keys of one's own
work. The core that everything below builds on is there and tested: an edit log with authors, undo of single steps, and
overlays. None of A to Q has been started.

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

## 8. Compared with VS Code

| Tier | There | Missing |
|---|---|---|
| **1. Daily use** | File tree, tabs, splits, command palette, going to files, themes, settings, terminal, extensions, find and replace in a file | Search across files, Git changes and diff, language servers, changing files in the tree, own shortcuts, snippets, session restore, updates |
| **2. Full development** | Previews | Debugging, tasks, tests, problems, outline, minimap, sticky lines, merge editor, several folders, trust |
| **3. Extended** | SSH, notebooks | WSL, containers, port forwarding, settings sync, other languages for menus |
| **4. Decide later** | | Live collaboration, browser version, speech |

Advantages that do not need AI: starting and memory, files of simulations and structures without other programs, also from
hosts, and nothing to install on a host.

## 9. Systems

| | Linux | macOS | Windows |
|---|---|---|---|
| State | Developed and used here | Built and partly tested by CI, used by nobody | Only the text core is tested. The window does not build |
| Packages | Built from source; deb, Flatpak and AppImage later | Signed and notarised image, Homebrew | Installer, winget |
| Watch for | Wayland and X11, input methods, drivers | Option key, notarising | ConPTY, long paths, antivirus delay |

Flatpak's sandbox gets in the way of compilers and terminals, so it comes second.

## 10. Security

Done: extensions get no keys from the environment; everything they send is checked; passwords for hosts go only to `ssh` and
only for that host's question; `ssh.json` is readable for the user only and is not sent to models; services with a key need
`https`; notebooks run nothing by themselves.

To do:

- Keep passwords in the keychain of the system instead of a file.
- Confine extensions and agents to what they need.
- Folders that are not trusted: no tasks, no agents, and extensions only after a question.
- Signed releases that can be rolled back, a check of dependencies in CI, and a list of what each release contains.
- No telemetry unless somebody switches it on and sees what is sent.
- A review by others before 1.0.

## 11. Testing

[docs/testing.md](docs/testing.md) says how. All tests run on Linux with `tools/check.sh`, many of them in the real window
without a display.

To do: compare pictures with those from before on each system, measure speed on a machine of its own, end extensions and
connections at random moments and check that no text is lost, and replay answers of models, also hostile ones.

## 12. Roadmap

In order. There are no dates, because they depend on who works on it.

| Phase | Contents | State |
|---|---|---|
| **0. Risky parts** | GPUI, overlays, comparing with VS Code, extension host | Done on Linux. The extension host was dropped |
| **1. A solid text editor** | Editing, colors, themes, tabs, splits, palette, settings, terminal | Mostly done. Missing: word wrap, search across files, own shortcuts, session restore, packages |
| **2. Files of science, near and far** | Extensions, SSH, PDF, images, videos, structures, VASP, VTK, notebooks | Done in a first version |
| **3. A developer's editor** | Git, language servers, problems, outline, tasks, changing files in the tree | Not started |
| **4. AI core** | Agents, evidence (A), grouped review (B), the editor's knowledge as tools (E), context inspector (H), sandbox (I), secret filter (J) | Chat and edits with Keep and Undo |
| **5. Public beta** | macOS and Windows used by people, signed packages, updates, documentation for users | Not started |
| **6. Lead on AI** | Undo by intent, several candidates, codemods, budgets, provenance, debugging, tours, living specs | Undo by step exists in the core |

- **Phase 1 is done when** this project is edited in it daily, the targets of section 3 hold, and no text is lost in tests
  with crashes.
- **Phase 3 is done when** Rust and Python projects are comfortable in it.
- **Phase 4 is done when** people review changes by agents faster than in the editor they use now, in a small study, and miss
  no more planted bugs.
- **1.0** needs the security review, a stable protocol for extensions, a check with screen readers, and a promise about
  support.

## 13. Risks

| Risk | Likelihood | Impact | Response |
|---|---|---|---|
| Scope grows without end | High | High | Phases with an end, extensions for special needs, known gaps written down |
| Missing Git, search and language servers keep people away | High | High | Phase 3 before more kinds of files |
| GPUI breaks or changes direction | Medium | High | One exact version, used in one crate, and the license allows a fork |
| Extensions harm their users | Medium | High | Confine and sign them before others can publish some |
| An agent does damage or leaks data | Medium | Critical | Sandbox, overlays, secret filter, questions |
| VASP suggestions are taken for checked results | Medium | High | Say that they are a start, name their sources, show warnings |
| Patents on HEVC, H.264 and AAC | Medium | Medium | Check before distributing those two extensions |
| Only Linux is really used | Certain | Medium | People with macOS and Windows before the beta |
| Others ship the same AI features | High | Medium | Evidence and review first, open formats |

## 14. Next steps

1. Search across files, and word wrap.
2. Git: what changed, beside the lines and in the tree, and a diff.
3. A client for language servers, which brings problems, completions and going to definitions.
4. Creating, renaming and deleting files in the tree.
5. Building the window on Windows, and somebody who uses it on macOS.
6. A first package for Linux.

### Open questions

| Question | Suggested default |
|---|---|
| Who is it for first: scientists with simulations on clusters, or developers? | Scientists: this is where it already does what others do not |
| Who builds it? | One person with language models, which is why section 2 has rule 6 |
| Business model? | A free editor |
| Is the name free? | Check trademarks for Tintwell before the beta |

## 15. Sources

Read directly:

- [GPUI moves to its own repository](https://zed.dev/blog/gpui-own-repository) and [GPUI 0.3.0 documentation](https://docs.rs/gpui/0.3.0/)
- VS Code's source, MIT, for themes, names of settings and shortcuts: [github.com/microsoft/vscode](https://github.com/microsoft/vscode)
- [AtomForge](https://github.com/albert-hzbn/AtomForge), MIT, for reading structures

Seen through search summaries only; confirm before relying on them:

- [Agent Client Protocol clients](https://agentclientprotocol.com/overview/clients)
- [Zed DeltaDB](https://zed.dev/blog/introducing-deltadb)
- [Sonar survey: trust gap](https://www.sonarsource.com/blog/ai-coding-trust-gap/), [verification figures](https://community.sonarsource.com/t/results-from-the-2026-state-of-code-developer-survey-are-here/172502) and [The Register's coverage](https://www.theregister.com/2026/01/09/devs_ai_code/)
- [Prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching)
