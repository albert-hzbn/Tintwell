# Tests

```sh
tools/check.sh                    # everything
tools/check.sh app                # one package
cargo test -p app --test window folders    # tests whose name has a word in it
SCREENSHOTS=/tmp/shots cargo test -p mesh-viewer --test window    # and look at the pictures
```

`tools/check.sh` runs the test programs side by side and shows what failing ones printed. The logs stay in
`target/check/`.

## Which kind

| What changed | Where its test goes |
|---|---|
| A function with an input and a result | `mod tests` at the end of the same file, or a file `tests.rs` beside it if it is long |
| Text or cursors | `crates/text/tests/buffer.rs`, `crates/editor/tests/editor.rs` |
| Anything in the window | The file for its topic in `crates/app/tests/window/` |
| Dialogs for files, and questions | `crates/app/tests/dialogs.rs` |
| An extension, seen by the user | `tests/window.rs` of the extension |
| Rules for the whole project | `crates/testing/tests/structure.rs` |

## In the window

`crates/testing` opens the editor's real window without a display, with real fonts and drawing, on a folder of its own
that goes away afterwards.

```rust
use testing::Test;

#[test]
fn saving_writes_the_file() {
    let mut t = Test::new("saving", "a.txt", "one\n");
    t.keys("x ctrl-s");
    t.wait("saving", |t| t.titles() == ["a.txt"]);
    assert_eq!(t.on_disk("a.txt"), "xone\n");
}
```

- **Do:** `keys`, `quick_keys` (which does not wait for what is in the background), `type_text`, `click_at`, `click`, `drag`, `wheel`, `click_button`, `open`, and `change` for what no key does.
- **Look:** `text`, `selected`, `position`, `titles`, `tree`, `offered`, `menu`, `notices`, `screen` (of the terminal), `copied`,
  `screenshot`, `count` (of pixels), and `work` for everything else in `Workspace`.
- **Wait** with `wait("what", |t| …)` for programs, hosts and models. Do not sleep: `wait` ends as soon as it is true, and
  says what was missing after a minute.
- The window is 900 pixels wide. The text starts `TEXT` pixels below its top, and a file without a path
  or an extension's page `TOP` pixels below it.
- If a test needs to see more, add a small function to `Workspace`, or to `crates/testing/src/looking.rs`.

An extension's test also has `EXTENSION`, as in `extensions/pdf-reader/tests/window.rs`. `EXTENSION.with(name, file, content)`
opens a file with the real program; then `view` looks at the `Viewer`, and `wait_for_pages` waits for the first picture.

## Stand-ins

- `crates/app/tests/fixtures/ssh` stands in for `ssh` and runs the commands on this computer. Use it with
  `t.change(|w, _, _| w.use_ssh(program, config))`.
- `extensions/github/tests/fixtures/gh` stands in for GitHub's `gh`, and writes down what it was asked.
- `testing::model_server` stands in for a model, and answers what the test says.
- Fixtures made by other programs are in the `tests/fixtures` folder of each package, with the script that made them if there is one.

## Those that need more

They are `#[ignore]`d and say what they need. Run one with `-- --ignored`, for example:

```sh
SSH_PROGRAM=/usr/bin/ssh SSH_HOST=me@host cargo test -p app --test window a_real_ssh_server -- --ignored
SSH_PROGRAM=/usr/bin/ssh SSH_HOST=me@host SSH_ANSWER=passphrase cargo test -p app --test window a_real_login -- --ignored
REAL_MODEL=name cargo test -p app --test window a_real_local_model -- --ignored    # with LM Studio running
PDF=/path/to/file.pdf cargo test -p pdf-reader --test window -- --ignored
cargo test -p github --test window -- --ignored    # reads from github.com, with the login of gh
tools/extensions/atomforge.sh target/debug && cargo test -p atomforge-app -- --ignored    # builds AtomForge first
SSH_PROGRAM=/path/to/ssh SSH_HOST=me@localhost cargo test -p atomforge-app -- --ignored host    # with a server on this computer
```

GitHub's CI runs everything on Linux, and there the tests with the real AtomForge too. On macOS it leaves out most window tests, because they press Linux shortcuts, and
on Windows it runs only `text`, `editor`, `syntax` and `extension`.
