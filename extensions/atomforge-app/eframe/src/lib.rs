//! Takes the place of `eframe` when AtomForge is built for the editor: it draws off-screen instead of into a window.
//!
//! AtomForge is not changed for this. It only sees the part of `eframe` that it uses. If the editor is not there, the
//! program runs by itself without being seen, which its own tests of the user interface need.

mod audience;
mod canvas;
mod input;
mod run;

pub use audience::{fetch, host};
pub use egui;
pub use egui_wgpu;
pub use egui_wgpu::wgpu;
pub use run::run_native;

/// A program, as in `eframe`.
pub trait App {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut Frame) {}

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut Frame);

    fn on_exit(&mut self) {}
}

/// What a program gets in each frame.
pub struct Frame {
    state: egui_wgpu::RenderState,
}

impl Frame {
    pub fn wgpu_render_state(&self) -> Option<&egui_wgpu::RenderState> {
        Some(&self.state)
    }
}

/// What a program gets when it starts.
#[non_exhaustive]
pub struct CreationContext<'a> {
    pub egui_ctx: egui::Context,
    pub wgpu_render_state: Option<egui_wgpu::RenderState>,
    _life: std::marker::PhantomData<&'a ()>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Renderer {
    #[default]
    Wgpu,
}

/// How the window should be. There is none, so only the way to draw matters.
#[derive(Clone, Default)]
pub struct NativeOptions {
    pub viewport: egui::ViewportBuilder,
    pub renderer: Renderer,
    pub wgpu_options: egui_wgpu::WgpuConfiguration,
}

pub type AppCreator<'a> = Box<
    dyn 'a
        + FnOnce(&CreationContext<'_>) -> Result<Box<dyn 'a + App>, Box<dyn std::error::Error + Send + Sync>>,
>;

#[derive(Debug)]
pub enum Error {
    AppCreation(Box<dyn std::error::Error + Send + Sync>),
    Wgpu(egui_wgpu::WgpuError),
    /// The editor is gone.
    Io(std::io::Error),
}

pub type Result<T = (), E = Error> = std::result::Result<T, E>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::AppCreation(error) => write!(f, "the program does not start: {error}"),
            Error::Wgpu(error) => write!(f, "nothing can be drawn: {error}"),
            Error::Io(error) => write!(f, "the editor cannot be reached: {error}"),
        }
    }
}

impl std::error::Error for Error {}
