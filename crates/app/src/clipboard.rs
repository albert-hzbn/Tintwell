//! Copying and pasting, also with what is selected on Linux, which the middle mouse button pastes.

use std::{rc::Rc, sync::Arc};

use futures::{
    FutureExt,
    future::{BoxFuture, Shared},
};
use gpui::{App, AppContext, ClipboardEntry, ClipboardItem, ClipboardReadError, Global, Task};

use crate::editor_view::AT_ONCE;

/// Goes along with lines that were copied without selecting them.
const WHOLE_LINES: &str = "whole lines";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Copied,
    Selected,
}

type Make = Arc<dyn Fn() -> ClipboardItem + Send + Sync>;

/// How to get a text that is still coming at once.
#[derive(Clone)]
enum Hurry {
    Make(Make),
    /// Makes somebody else call `arrived`.
    Ask(Rc<dyn Fn(&mut App)>),
}

/// Large texts that are still being put together. What is copied or pasted next has to wait for them.
#[derive(Default)]
struct Coming {
    last: usize,
    all: Vec<(usize, Kind, Hurry)>,
}

impl Global for Coming {}

/// A text to be copied, maybe as lines that should become lines of their own again.
fn item(text: String, whole_lines: bool) -> ClipboardItem {
    match whole_lines {
        true => ClipboardItem::new_string_with_metadata(text, WHOLE_LINES.into()),
        false => ClipboardItem::new_string(text),
    }
}

/// Nothing never replaces what was copied before.
fn write(kind: Kind, item: ClipboardItem, cx: &App) {
    if size(&item) == 0 {
        return;
    }
    match kind {
        Kind::Copied => cx.write_to_clipboard(item),
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        Kind::Selected => cx.write_to_primary(item),
        // Other systems have no such thing.
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        Kind::Selected => {}
    }
}

/// How many bytes of text it has.
pub fn size(item: &ClipboardItem) -> usize {
    let texts = item.entries().iter().map(|entry| match entry {
        ClipboardEntry::String(text) => text.text().len(),
        _ => 0,
    });
    texts.sum()
}

/// Something newer takes the place of what is still coming.
fn forget(kind: Kind, cx: &mut App) {
    cx.default_global::<Coming>().all.retain(|(_, other, _)| *other != kind);
}

fn expect(kind: Kind, hurry: Hurry, cx: &mut App) -> usize {
    forget(kind, cx);
    let coming = cx.default_global::<Coming>();
    coming.last += 1;
    coming.all.push((coming.last, kind, hurry));
    coming.last
}

/// Something that was expected is there. It counts unless something newer was copied.
fn arrived(id: usize, item: ClipboardItem, cx: &mut App) {
    let coming = cx.default_global::<Coming>();
    if let Some(index) = coming.all.iter().position(|(other, ..)| *other == id) {
        let (_, kind, _) = coming.all.remove(index);
        write(kind, item, cx);
    }
}

/// Says that something will be copied. Returns what to call with the text, and whether it is whole lines.
/// `hurry` has to make that happen, for whoever wants to paste it before.
pub fn copy_soon(hurry: Rc<dyn Fn(&mut App)>, cx: &mut App) -> impl FnOnce(String, bool, &mut App) + use<> {
    let id = expect(Kind::Copied, Hurry::Ask(hurry), cx);
    move |text, whole_lines, cx| arrived(id, item(text, whole_lines), cx)
}

fn write_later(kind: Kind, make: Make, cx: &mut App) {
    let id = expect(kind, Hurry::Make(make.clone()), cx);
    cx.spawn(async move |cx| {
        let item = cx.background_spawn(async move { make() }).await;
        cx.update(|cx| arrived(id, item, cx));
    })
    .detach();
}

/// Finishes copying at once, before something else needs what was copied.
pub fn catch_up(cx: &mut App) {
    while let Some((id, _, hurry)) = cx.default_global::<Coming>().all.first().cloned() {
        match hurry {
            Hurry::Make(make) => arrived(id, make(), cx),
            Hurry::Ask(ask) => ask(cx),
        }
        // Whoever wanted to copy it may be gone.
        cx.default_global::<Coming>().all.retain(|(other, ..)| *other != id);
    }
}

pub fn copy(text: String, cx: &mut App) {
    if !text.is_empty() {
        forget(Kind::Copied, cx);
        write(Kind::Copied, item(text, false), cx);
    }
}

/// Copies lines that should become lines of their own again, wherever the cursor is.
pub fn copy_lines(text: String, cx: &mut App) {
    if !text.is_empty() {
        forget(Kind::Copied, cx);
        write(Kind::Copied, item(text, true), cx);
    }
}

/// Copies a text that takes a moment to put together.
pub fn copy_later(make: impl Fn() -> String + Send + Sync + 'static, whole_lines: bool, cx: &mut App) {
    write_later(Kind::Copied, Arc::new(move || item(make(), whole_lines)), cx);
}

/// What was copied, or what is selected. Large texts, and those of other programs, take a moment to arrive.
#[derive(Clone)]
pub enum Pasted {
    Here(Arc<ClipboardItem>),
    Coming(Shared<BoxFuture<'static, Option<Arc<ClipboardItem>>>>),
}

impl Pasted {
    /// Nothing if there is nothing to paste.
    pub fn from(mut reading: Task<Result<Option<ClipboardItem>, ClipboardReadError>>) -> Option<Self> {
        if let Some(item) = (&mut reading).now_or_never() {
            return Some(Self::Here(Arc::new(item.ok()??)));
        }
        Some(Self::Coming(reading.map(|item| item.ok()?.map(Arc::new)).boxed().shared()))
    }

    /// The item, if it has arrived.
    pub fn item(&self) -> Option<&Arc<ClipboardItem>> {
        match self {
            Self::Here(item) => Some(item),
            Self::Coming(item) => item.peek()?.as_ref(),
        }
    }

    /// Its text if it has arrived, unless it is so long that it can only be meant for an editor.
    pub fn short_text(&self) -> Option<String> {
        self.item().filter(|item| size(item) <= AT_ONCE)?.text()
    }

    /// Ends when the item has arrived, or when it is clear that none will.
    pub async fn arrives(self) {
        if let Self::Coming(item) = self {
            item.await;
        }
    }
}

/// What to paste, without waiting for it.
pub fn pasted(cx: &mut App) -> Option<Pasted> {
    catch_up(cx);
    Pasted::from(cx.read_from_clipboard_async())
}

/// What the middle mouse button pastes, without waiting for it.
pub fn pasted_selection(cx: &mut App) -> Option<Pasted> {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if let Some(reading) = gpui_platform_linux::read_from_primary_async() {
        catch_up(cx);
        return Pasted::from(reading);
    }
    Some(Pasted::Here(Arc::new(selection(cx)?)))
}

/// Whether it is lines that were not selected.
pub fn is_whole_lines(item: &ClipboardItem) -> bool {
    let is_lines = |e: &ClipboardEntry| matches!(e, ClipboardEntry::String(s) if s.metadata.as_deref() == Some(WHOLE_LINES));
    item.entries().iter().any(is_lines)
}

/// Offers a selection to the middle mouse button, here and in other programs.
pub fn offer_selection(text: String, cx: &mut App) {
    if !text.is_empty() {
        forget(Kind::Selected, cx);
        write(Kind::Selected, item(text, false), cx);
    }
}

/// Offers one that takes a moment to put together.
pub fn offer_selection_later(make: impl Fn() -> String + Send + Sync + 'static, cx: &mut App) {
    if cfg!(any(target_os = "linux", target_os = "freebsd")) {
        write_later(Kind::Selected, Arc::new(move || item(make(), false)), cx);
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn selection(cx: &mut App) -> Option<ClipboardItem> {
    catch_up(cx);
    cx.read_from_primary()
}

#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
pub fn selection(_: &mut App) -> Option<ClipboardItem> {
    None
}
