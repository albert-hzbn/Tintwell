# Working on Tintwell

A native text editor in Rust with its own extensions, for people who should not have to wait. This file is
for language models and people who change the code. It is short on purpose; follow its links when you need more.

| Read | When |
|---|---|
| [docs/modules.md](docs/modules.md) | You look for the file to change. One line for each source file |
| [docs/architecture.md](docs/architecture.md) | You need to know how the parts work together |
| [docs/recipes.md](docs/recipes.md) | You add a command, a setting, a kind of file, a VASP tag or something for SSH |
| [docs/extensions.md](docs/extensions.md) | You write or change an extension |
| [docs/testing.md](docs/testing.md) | You write a test, or one fails |
| [STATUS.md](STATUS.md) | You want to know what works, what was measured, and what is missing |
| [PLAN.md](PLAN.md) | You want to know where this goes |

## Commands

```sh
tools/check.sh                    # format, lints and all tests: run it before you are done
tools/check.sh app vasp-input     # format and lints, and the tests of these packages
tools/check.sh --quick            # format, lints and structure, without the other tests
tools/extensions/build.sh dev     # builds target/debug/tintwell with its extensions beside it
tools/extensions/new.sh ID NAME DESCRIPTION ENDING    # starts an extension that works
```

## Rules

- **The user interface never waits** for a disk, a host, an extension or a model. Such work goes to
  `cx.background_spawn`, and its result comes back in `cx.spawn`.
- **No text gets lost.** Saving is atomic, files that changed on disk are not overwritten without a question,
  and closing asks about unsaved changes.
- **What comes from outside is checked**: files, answers of extensions, hosts and models. It may lead to a
  message, never to a panic.
- **Secrets stay here.** `ssh.json` may have passwords. Do not print, log or send what is in it, and keep it
  away from models. AI settings name the variable with a key, not the key.
- **Nothing runs without need.** An extension starts with the first file for it and ends with the last.
- **Licenses:** do not copy from code under the GPL, which Zed's `editor` crate is. A new dependency of an
  extension goes into its `LICENSES.md` with `tools/extensions/licenses.py ID`.

## Style

- One topic for each file, at most 700 lines. A module `x.rs` that grows gets a folder `x/` with files for
  its topics, which have their own `impl X` blocks. What only they share is `pub(super)`.
- Each file starts with a `//!` comment whose first sentence says what it is for. `docs/modules.md` is made
  from these: `UPDATE=1 cargo test -p testing --test structure`.
- `crates/atomforge` is a translation. Keep its functions as they are, so that they can be compared with AtomForge.
- Imports have names. `use super::*;` is only for test modules.
- Versions of dependencies are in the `Cargo.toml` of the workspace, once.
- Comments say why, in plain words. Names say what. Tests are named after what they show, such as
  `a_file_changed_by_another_program_is_not_overwritten`.
- Texts for users are short, in plain words, and say what to do.
- What was not tried is not called working. STATUS.md says how something was tested.

`crates/testing/tests/structure.rs` checks most of this section.

## With a change

1. Find the files in `docs/modules.md`, and read them whole. They are short enough.
2. Write or change the test that shows it.
3. Run `tools/check.sh`.
4. If users notice the change, update README.md (how to use it) and STATUS.md (what works, and gaps).
