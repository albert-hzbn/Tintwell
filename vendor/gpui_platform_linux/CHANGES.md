# Changes to gpui_platform_linux 0.3.0

This is version 0.3.0 from crates.io (Apache-2.0, see LICENSE-APACHE), changed for Tintwell so that the clipboard
does not hold up the window. The root `Cargo.toml` uses it with `[patch.crates-io]`.

- `read_from_clipboard_async` reads in the background with Wayland, if the item is larger than 1 MB or comes from
  another program. Before, it was read on the thread of the window.
- `read_from_primary_async` is new and does the same for the primary selection.
- What was copied is shared instead of copied when another program asks for it.
- If an offer has text that can not be read, its pictures are no longer tried.

X11 is as it was. Changed files say so in their first lines: `src/gpui_platform_linux.rs`, `src/linux.rs`,
`src/linux/platform.rs`, `src/linux/wayland.rs`, `src/linux/wayland/client.rs`, `src/linux/wayland/clipboard.rs`.
`Cargo.lock` and `Cargo.toml.orig` were left out, and `rustfmt.toml` keeps the formatting.

With a new version of GPUI: take the new crate, make these changes again, or drop the folder and the patch if GPUI
does this itself by then.
