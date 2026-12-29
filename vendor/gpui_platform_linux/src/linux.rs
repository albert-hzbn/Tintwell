// Changed for Tintwell, see CHANGES.md in the folder of this crate.
mod dispatcher;
mod display_connection;
mod headless;
mod keyboard;
mod platform;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod power;
mod system_notifications;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod text_system;
#[cfg(feature = "wayland")]
mod wayland;
#[cfg(feature = "x11")]
mod x11;

#[cfg(any(feature = "wayland", feature = "x11"))]
mod xdg_desktop_portal;

pub use dispatcher::*;
pub(crate) use display_connection::{Backend, DisplayConnection, select_backend};
pub(crate) use headless::*;
pub(crate) use keyboard::*;
pub(crate) use platform::*;
#[cfg(any(feature = "wayland", feature = "x11"))]
pub(crate) use text_system::*;
#[cfg(feature = "wayland")]
pub(crate) use wayland::*;
#[cfg(feature = "x11")]
pub(crate) use x11::*;

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use gpui::{ClipboardItem, ClipboardReadError, Task, WindowingModes};

/// Returns the default platform implementation for the current OS.
///
/// A windowed platform connects to the display server the process environment names, or starts
/// headless when it names none, and can switch between those modes later. A headless platform
/// stays headless.
pub fn current_platform(headless: bool) -> Rc<dyn gpui::Platform> {
    if headless || std::env::var_os("GPUI_HEADLESS").is_some() {
        linux_platform(WindowingModes::HEADLESS)
    } else {
        linux_platform(WindowingModes::all())
    }
}

/// Returns a platform that may switch among `allowed_modes`.
///
/// It starts windowed in the process's own environment, or headless if that names no allowed
/// display server. Set another initial mode with [`gpui::Application::with_windowing`].
pub fn linux_platform(allowed_modes: WindowingModes) -> Rc<dyn gpui::Platform> {
    let platform = Rc::new(LinuxPlatform::new(allowed_modes));
    PLATFORM.with_borrow_mut(|current| *current = Rc::downgrade(&platform));
    platform
}

thread_local! {
    /// The platform of this thread, for what GPUI's `Platform` has no function for.
    static PLATFORM: RefCell<Weak<LinuxPlatform>> = const { RefCell::new(Weak::new()) };
}

/// Reads the primary selection without waiting for the program that it belongs to. Returns nothing on a thread
/// without such a platform, such as in tests.
pub fn read_from_primary_async() -> Option<Task<Result<Option<ClipboardItem>, ClipboardReadError>>> {
    let platform = PLATFORM.with_borrow(Weak::upgrade)?;
    Some(platform.read_from_primary_async())
}
