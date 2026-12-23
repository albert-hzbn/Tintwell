# Text editor

A native editor in Rust that runs VS Code extensions. See [PLAN.md](PLAN.md) for the goals and
[STATUS.md](STATUS.md) for what works today.

## Build and run

Needs [rustup](https://rustup.rs) (which installs the right Rust by itself), Node 22 or later, and Git.
On Linux also the development packages for `xkbcommon`, `wayland`, `xcb`, `fontconfig` and `freetype`.

```sh
tools/exthost/setup.sh          # fetches pinned VS Code source and builds its extension host
cargo run --release -p app -- FILE
```

Without the first step the editor works, but without extensions.
`--extension FOLDER` loads an unpacked extension, and `--no-extensions` turns them all off.

## Menus and shortcuts

Every command is in the menu bar with its shortcut, and in the command palette (Ctrl+Shift+P, or
Cmd+Shift+P on macOS). `F10` or `Alt` with a menu's first letter opens the menus from the keyboard;
Selection is `Alt+S`. Help > Keyboard Shortcuts searches all of them.

## Languages

Text gets colors by its language, which comes from the file name or a script's first line. Clicking the
language in the status bar changes it. The grammars come from the
[`bat`](https://github.com/sharkdp/bat) project; [GRAMMAR_LICENSES.md](GRAMMAR_LICENSES.md) has their licenses.

## Terminal

Ctrl+` shows it. Keys that programs in it need, such as Ctrl+C and Alt+F, go to the program
inside. The shortcuts for tabs, zoom, AI and the terminal itself still work there. Copy and paste are Ctrl+Shift+C and
Ctrl+Shift+V.

## SSH

Remote > Connect to SSH Host offers the hosts in `~/.ssh/config` and takes others, such as `user@host`. It
uses the system's `ssh` with its keys, agent and jump hosts. If logging in needs an answer, `ssh` asks in
the terminal and the editor never sees it. From then on files, new texts and terminals belong to the host,
until Remote > Disconnect. The host needs nothing but a POSIX shell with the usual tools.

## AI

AI > Choose Model lists the models of every service that answers. Nothing is sent before you choose one,
and afterwards only when you ask. The panel says whether a model runs on this computer or where the text goes.

| Service | What it needs |
|---|---|
| Ollama, LM Studio, llama.cpp | Their server running on its usual port |
| Claude | `ant auth login   # or set ANTHROPIC_API_KEY, ant CLI: https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart` |
| OpenAI, OpenRouter | `OPENAI_API_KEY` or `OPENROUTER_API_KEY` |
| Anything else with an OpenAI-compatible address | An entry in AI > AI Settings, as below |

```json
{ "providers": [{ "name": "Work", "url": "https://models.example.com/v1", "key_variable": "WORK_KEY" }] }
```

Settings name the environment variable that holds a key, never the key. Services with a key need `https`,
unless they run on this computer. An edit by a model is marked and waits for Keep or Undo; its undo works
even after you typed elsewhere. Claude Opus 5.6 needs an organization with 30-day data retention. If a
Claude model's safety checks decline a request, the API may let another Claude model answer it.

## Layout

| Folder | Contents |
|---|---|
| `crates/text` | Text storage: rope, authored edit log, undo by step, overlays, anchors |
| `crates/editor` | Cursors, movement and editing commands, independent of the screen |
| `crates/ai` | Language models, local and hosted |
| `crates/exthost` | Runs VS Code's extension host and implements the editor's side of its protocol |
| `crates/app` | The window with menus, terminal, SSH and AI panel, built on GPUI |
| `tools/exthost` | Builds the extension host and generates `crates/exthost/src/protocol.rs` |

## Test

```sh
cargo test --workspace
cargo run --release -p text --example bench

# Against the installed VS Code, with a temporary profile. Opens and closes windows for about ten minutes.
cargo build --profile dist -p app && node tools/bench/compare.mjs
```

The tests in `crates/exthost/tests` start real extensions and need the setup step.

## Updating VS Code

Put the new commit in `tools/exthost/VSCODE_COMMIT`, run `tools/exthost/setup.sh`, review the diff of
`protocol.rs`, and run the tests. The host and `protocol.rs` must always come from the same commit.
