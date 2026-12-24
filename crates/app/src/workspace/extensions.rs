//! The list of extensions, adding and removing them, and the tabs that they show files in.

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicUsize, Ordering},
    },
};

use extension::{Known, Manifest, Process, Store, notebook::Start};
use gpui::{AppContext, Context, Entity, Focusable, InteractiveElement, PathPromptOptions, Window};

use crate::{
    commands::{OpenPreview, ShowExtensions},
    context_menus::Clicked,
    kernel::{self, Kernel},
    picker::{Picker, PickerItem},
    preferences::Listed,
    problem::Severity,
    settings,
    viewer::{Fetch, Viewer, ViewerEvent},
    workspace::{NoticeAction, Picking, Place, TabId, Workspace, name},
};

#[derive(Default)]
pub(crate) struct Extensions {
    store: Store,
    /// How many were added.
    pub count: usize,
    /// What came with the editor or was added, for the button that shows a preview.
    previews: Vec<Manifest>,
    /// Tabs keep the processes that they use, so a process ends with the last of its tabs.
    running: HashMap<String, Weak<Process>>,
}

/// A file that an extension shows.
pub(crate) struct Viewed {
    /// Where to read it on this computer.
    pub path: PathBuf,
    /// Whether the text of the file can be open beside this.
    pub is_preview: bool,
    /// The host and the path there, if this is a copy of a file on a host.
    pub remote: Option<(String, String)>,
    pub extension: String,
    pub extension_name: String,
    /// For such a copy: what is in the same folder on the host, and how to get it.
    pub beside: Option<(Vec<String>, Fetch)>,
    /// Removes the copy when the tab closes.
    pub _copy: Option<Copy>,
}

/// Where a copy of a file on a host comes from.
pub(crate) struct Origin {
    pub host: String,
    pub path: String,
    pub copy: Copy,
    pub beside: (Vec<String>, Fetch),
}

impl PartialEq for Viewed {
    fn eq(&self, other: &Self) -> bool {
        match (&self.remote, &other.remote) {
            (None, None) => self.path == other.path,
            (a, b) => a == b,
        }
    }
}

/// A folder with a file from a host, which only this user can enter.
pub(crate) struct Copy(PathBuf);

impl Copy {
    /// Writes the file, and returns its path too.
    pub fn new(name: &str, content: &[u8]) -> io::Result<(Copy, PathBuf)> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let time = std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.subsec_nanos());
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("te-{}-{number}-{time:x}", std::process::id()));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // Fails if it exists, so nobody else can have prepared it.
        builder.create(&folder)?;
        let copy = Copy(folder);
        let path = copy.0.join(name);
        std::fs::write(&path, content)?;
        Ok((copy, path))
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What to do after an extension was added.
#[derive(Clone)]
pub(crate) enum Then {
    Nothing,
    Open(PathBuf),
    OpenRemote(String),
    /// Shows it although it opens as text.
    Preview(PathBuf),
    PreviewRemote(String),
}

/// What can be done with an extension that was added.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Step {
    Keep,
    Update,
    Remove,
}

impl Workspace {
    /// Uses the extensions in this store.
    pub fn use_extensions(&mut self, store: Store, window: &mut Window, cx: &mut Context<Self>) {
        self.extensions.store = store;
        self.count_extensions(cx);
        // The file that the editor was started with is already open.
        self.find_helper(self.tab_id(), true, window, cx);
    }

    /// For the settings dialog.
    pub(crate) fn listed_extensions(&self) -> Vec<Listed> {
        let list = self.extensions.store.list().into_iter();
        let list = list.map(|known| Listed {
            id: known.id.clone(),
            name: known.name().to_owned(),
            about: match &known.added {
                Some(Err(reason)) => format!("does not work: {reason}"),
                _ => known.manifest().map(|m| m.description.clone()).unwrap_or_default(),
            },
            is_added: known.added.is_some(),
            has_update: known.has_update(),
            is_shipped: known.shipped.is_some(),
        });
        list.collect()
    }

    fn count_extensions(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.preferences().cloned() {
            let listed = self.listed_extensions();
            view.update(cx, |view, cx| view.set_extensions(listed, cx));
        }
        let all = self.extensions.store.list();
        self.extensions.previews = all.iter().filter_map(|known| known.manifest().cloned()).collect();
        self.extensions.count = all.iter().filter(|known| known.added.is_some()).count();
        cx.notify();
    }

    /// The view of the active tab, if an extension shows its file.
    pub fn viewer(&self) -> Option<&Entity<Viewer>> {
        self.active_viewer()
    }

    pub(crate) fn extension_for(&self, path: &Path) -> Option<Known> {
        self.extensions.store.for_file(path)
    }

    /// Shows the file of the active text as an extension draws it, in another tab.
    fn open_preview(&mut self, _: &OpenPreview, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.tab_id();
        if self.has_helper() {
            return self.set_helper(id, None, window, cx);
        }
        if self.helper_for(id).is_some() {
            return self.find_helper(id, true, window, cx);
        }
        match self.active_place() {
            Place::Local(file) => self.preview(&file.path.clone(), window, cx),
            Place::Remote(file) => self.preview_remote(file.path.clone(), window, cx),
            Place::New | Place::Viewed(_) => {}
        }
    }

    /// Whether an extension helps to change the active text.
    fn has_helper(&self) -> bool {
        let is_text = matches!(self.active_place(), Place::Local(_) | Place::Remote(_));
        is_text && self.active_viewer().is_some()
    }

    /// What the extension is called that helps to change the active text.
    pub(crate) fn helper_name(&self) -> Option<String> {
        let (id, _) = self.shown_with(self.tab_id())?;
        self.extensions
            .previews
            .iter()
            .find(|manifest| manifest.id == id)
            .map(|manifest| manifest.name.clone())
    }

    fn helper_for(&self, id: TabId) -> Option<Known> {
        let path = match self.place_of(id)? {
            Place::Local(file) => &file.path,
            Place::Remote(file) => Path::new(&file.path),
            Place::New | Place::Viewed(_) => return None,
        };
        self.extensions.store.for_editing(path)
    }

    /// Shows a text with the extension that helps to change it. If that was not added, `offers` tells the
    /// user that there is one.
    pub(crate) fn find_helper(
        &mut self,
        id: TabId,
        offers: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(known) = self.helper_for(id).filter(|_| self.shown_with(id).is_none()) else { return };
        if known.is_usable() {
            self.set_helper(id, Some((known.id.clone(), known.name().to_owned())), window, cx);
        } else if offers {
            let path = match self.place_of(id) {
                Some(Place::Local(file)) => file.path.clone(),
                Some(Place::Remote(file)) => file.path.clone().into(),
                _ => return,
            };
            self.offer_extension(&known, &path, Then::Nothing, cx);
        }
    }

    /// The host of a text, or nothing if it is here, and its folder.
    fn whereabouts(&self, id: TabId) -> Option<(String, PathBuf)> {
        match self.place_of(id)? {
            Place::Local(file) => Some((String::new(), file.path.parent()?.to_owned())),
            Place::Remote(file) => {
                Some((file.connection.host.clone(), crate::ssh::folder_of(&file.path).into()))
            }
            Place::New | Place::Viewed(_) => None,
        }
    }

    /// Starts the program that runs the code of a notebook, where its file is.
    fn start_kernel(&mut self, id: TabId, start: &Start, cx: &mut Context<Self>) {
        let Some((_, viewer)) = self.shown_with(id) else { return };
        let Some(notebook) = viewer.read(cx).notebook().cloned() else { return };
        let Some((host, folder)) = self.whereabouts(id) else { return };
        let wanted = self.pythons.get(&host).and_then(|path| path.as_str()).unwrap_or_default().to_owned();
        let command = match self.place_of(id) {
            Some(Place::Remote(file)) => {
                let (script, arguments) = kernel::script(start, &wanted, &folder.to_string_lossy());
                let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
                Ok(file.connection.program(script, &arguments))
            }
            _ => kernel::command(start, &wanted, &folder),
        };
        let started = command.and_then(|command| {
            let program = command.get_program().to_string_lossy().into_owned();
            Kernel::start(command).map_err(|error| format!("{program} cannot be started: {error}"))
        });
        notebook.update(cx, |notebook, cx| {
            notebook.chosen_python = wanted;
            notebook.started(started, cx);
        });
    }

    fn remember_python(&mut self, id: TabId, path: &str, cx: &mut Context<Self>) {
        let Some((host, _)) = self.whereabouts(id) else { return };
        match path.is_empty() {
            true => drop(self.pythons.remove(&host)),
            false => drop(self.pythons.insert(host, path.into())),
        }
        let all = self.pythons.clone().into();
        self.remember(vec![(settings::PYTHONS, all)], cx);
    }

    pub(crate) fn known_extensions(&self) -> Vec<Known> {
        self.extensions.store.list()
    }

    /// What the button says that shows the active text with an extension, if one can.
    pub(crate) fn preview_label(&self) -> Option<String> {
        if self.has_helper() {
            return Some("Show as Text".into());
        }
        let path = match self.active_place() {
            Place::Local(file) => &file.path,
            Place::Remote(file) => Path::new(&file.path),
            Place::New | Place::Viewed(_) => return None,
        };
        let previews = &self.extensions.previews;
        if let Some(manifest) = previews.iter().find(|manifest| manifest.edits(path)) {
            return Some(format!("Open with {}", manifest.name));
        }
        let manifest = previews.iter().find(|manifest| manifest.previews(path))?;
        let label = manifest.preview_label.as_str();
        Some(if label.is_empty() { "Preview" } else { label }.to_owned())
    }

    pub(crate) fn preview_for(&mut self, path: &Path, cx: &mut Context<Self>) -> Option<Known> {
        let known = self.extensions.store.for_preview(path);
        if known.is_none() {
            let text = format!("No extension has a preview for {}", name(path));
            self.notify(Severity::Info, text, NoticeAction::None, cx);
        }
        known
    }

    fn preview(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(known) = self.preview_for(path, cx) {
            self.view_file(&known, path, window, cx);
        }
    }

    /// Shows a file with an extension, or offers to add the extension.
    pub(crate) fn view_file(
        &mut self,
        known: &Known,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !known.is_usable() {
            let opens = known.manifest().is_some_and(|m| m.opens(path));
            let then = if opens { Then::Open(path.into()) } else { Then::Preview(path.into()) };
            return self.offer_extension(known, path, then, cx);
        }
        // A new file has no real path yet, but its folder has.
        let real = path.canonicalize().or_else(|error| match (path.parent(), path.file_name()) {
            (Some(folder), Some(name)) if !path.exists() => Ok(folder.canonicalize()?.join(name)),
            _ => Err(error),
        });
        match real {
            Ok(path) => self.show_viewed(known, path, None, window, cx),
            Err(error) => {
                let text = format!("Cannot open {}: {error}", path.display());
                self.notify(Severity::Error, text, NoticeAction::None, cx);
            }
        }
    }

    pub(crate) fn show_viewed(
        &mut self,
        known: &Known,
        path: PathBuf,
        from: Option<Origin>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut beside = None;
        let from = from.map(|from| {
            beside = Some(from.beside);
            ((from.host, from.path), from.copy)
        });
        let (remote, copy) = from.unzip();
        let is_preview = known.manifest().is_some_and(|manifest| manifest.previews(&path));
        let viewed = Viewed {
            path,
            is_preview,
            remote,
            extension: known.id.clone(),
            extension_name: known.name().to_owned(),
            beside,
            _copy: copy,
        };
        self.show_opened(Place::Viewed(viewed), "", window, cx);
    }

    pub(crate) fn offer_extension(&mut self, known: &Known, path: &Path, then: Then, cx: &mut Context<Self>) {
        let text = match &known.added {
            Some(Err(reason)) => format!("{} does not work: {reason}", known.name()),
            _ => format!("{} opens with the extension {}", name(path), known.name()),
        };
        self.notify(Severity::Info, text, NoticeAction::AddExtension(known.id.clone(), then), cx);
    }

    /// Starts to show the file of a tab. Called again, it reads the file again.
    pub(crate) fn start_viewer(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some((extension, viewer)) = self.shown_with(id) else { return };
        let known = self.extensions.store.get(&extension);
        let Some(Known { added: Some(Ok(manifest)), .. }) = known else {
            return viewer.update(cx, |v, cx| v.close(cx));
        };
        match self.process(&manifest) {
            Ok(process) => viewer.update(cx, |v, cx| v.open(process, window, cx)),
            Err(error) => viewer.update(cx, |v, cx| v.fail(format!("it does not start: {error}"), cx)),
        }
    }

    fn process(&mut self, manifest: &Manifest) -> io::Result<Arc<Process>> {
        let running = self.extensions.running.get(&manifest.id).and_then(Weak::upgrade);
        if let Some(process) = running.filter(|p| !p.has_ended()) {
            return Ok(process);
        }
        let process = Arc::new(Process::start(&self.extensions.store.program(manifest))?);
        self.extensions.running.insert(manifest.id.clone(), Arc::downgrade(&process));
        Ok(process)
    }

    pub(crate) fn viewer_event(
        &mut self,
        id: TabId,
        event: &ViewerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ViewerEvent::MenuWanted(at) => {
                // The cells of a notebook are texts.
                let cells = self.active_viewer().is_some_and(|v| v.read(cx).notebook().is_some());
                let clicked = if cells { Clicked::Text } else { Clicked::Pages };
                self.show_context_menu(clicked, *at, window, cx)
            }
            ViewerEvent::TextReady => self.text_ready(id, cx),
            ViewerEvent::Fill(fill) => self.fill_form(id, fill, window, cx),
            ViewerEvent::Start(start) => self.start_kernel(id, start, cx),
            ViewerEvent::ChoosePython(path) => self.remember_python(id, path, cx),
            ViewerEvent::Filled(files) => self.form_filled(id, files, window, cx),
            ViewerEvent::Retry => {
                let Some((extension, viewer)) = self.shown_with(id) else { return };
                if viewer.read(cx).is_closed() {
                    self.add_extension(extension, Then::Nothing, window, cx);
                } else {
                    window.focus(&viewer.focus_handle(cx), cx);
                    self.start_viewer(id, window, cx);
                }
            }
        }
    }

    /// Reads files again that another program has written, as when a document is made anew.
    pub(crate) fn refresh_viewers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for id in self.viewed_tabs(None) {
            let outdated = self.viewed(id).is_some_and(|(_, v)| {
                let viewer = v.read(cx);
                viewer.is_shown() && viewer.is_outdated()
            });
            if outdated {
                self.start_viewer(id, window, cx);
            }
        }
    }

    pub(crate) fn show_extensions(
        &mut self,
        _: &ShowExtensions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.count_extensions(cx);
        let all = self.extensions.store.list();
        let item = |known: &Known| {
            let state = match &known.added {
                None => "Enter adds it".into(),
                Some(Err(reason)) => format!("does not work: {reason}"),
                Some(Ok(_)) if known.has_update() => "added, with an update".into(),
                Some(Ok(manifest)) => format!("added, version {}", manifest.version),
            };
            let about = known.manifest().map_or("", |m| &m.description);
            let label =
                if about.is_empty() { known.name().into() } else { format!("{}: {about}", known.name()) };
            PickerItem::new(label, state)
        };
        let mut items: Vec<_> = all.iter().map(item).collect();
        items.push(PickerItem::new("Add from a folder…", "it can do whatever you can, so trust its source"));
        let ids = all.into_iter().map(|known| known.id).collect();
        let view = cx.new(|cx| Picker::new("Add or remove an extension", "No such extension", items, cx));
        self.pick(view, Picking::Extension(ids), window, cx);
    }

    pub(crate) fn picked_extension(
        &mut self,
        ids: Vec<String>,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = ids.get(index) else { return self.ask_for_extension(window, cx) };
        let Some(known) = self.extensions.store.get(id) else { return };
        if known.added.is_none() {
            return self.add_extension(id.clone(), Then::Nothing, window, cx);
        }
        let mut steps = vec![(Step::Remove, format!("Remove {}", known.name()))];
        if known.has_update() {
            let version = known.shipped.as_ref().map_or("", |m| &m.version);
            steps.insert(0, (Step::Update, format!("Update {} to version {version}", known.name())));
        }
        steps.push((Step::Keep, "Keep it as it is".into()));
        let items = steps.iter().map(|(_, label)| PickerItem::new(label.clone(), "")).collect();
        let steps = steps.into_iter().map(|(step, _)| step).collect();
        let view = cx.new(|cx| Picker::new(known.name(), "", items, cx));
        self.pick(view, Picking::ExtensionStep(id.clone(), steps), window, cx);
    }

    pub(crate) fn picked_step(
        &mut self,
        id: String,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match step {
            Step::Keep => {}
            Step::Update => self.add_extension(id, Then::Nothing, window, cx),
            Step::Remove => {
                self.stop_extension(&id, cx);
                let shown = self.extensions.store.get(&id).map_or(id.clone(), |k| k.name().to_owned());
                let (severity, text) = match self.extensions.store.remove(&id) {
                    Ok(()) => (Severity::Info, format!("{shown} was removed")),
                    Err(error) => (Severity::Error, format!("Cannot remove {shown}: {error}")),
                };
                self.notify(severity, text, NoticeAction::None, cx);
                self.count_extensions(cx);
            }
        }
    }

    /// Adds an extension that came with the editor.
    pub(crate) fn add_extension(
        &mut self,
        id: String,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_extension(&id, cx);
        self.add_with(move |store| store.add_shipped(&id), then, window, cx);
    }

    /// Adds an extension from any folder.
    pub fn add_extension_from(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // One with the same id gets replaced, and it must not run meanwhile.
        if let Ok(manifest) = Manifest::read(&folder) {
            self.stop_extension(&manifest.id, cx);
        }
        self.add_with(move |store| store.add(&folder), Then::Nothing, window, cx);
    }

    fn add_with(
        &mut self,
        add: impl FnOnce(&Store) -> io::Result<Manifest> + Send + 'static,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = self.extensions.store.clone();
        let adding = cx.background_spawn(async move { add(&store) });
        cx.spawn_in(window, async move |this, cx| {
            let added = adding.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.count_extensions(cx);
                match added {
                    Ok(manifest) => this.extension_added(&manifest, then, window, cx),
                    Err(error) => {
                        let text = format!("The extension was not added: {error}");
                        this.notify(Severity::Error, text, NoticeAction::None, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn extension_added(
        &mut self,
        manifest: &Manifest,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for id in self.viewed_tabs(Some(&manifest.id)) {
            self.start_viewer(id, window, cx);
        }
        for id in self.text_tabs() {
            self.find_helper(id, false, window, cx);
        }
        match then {
            Then::Open(path) => self.open_path(&path, window, cx),
            Then::OpenRemote(path) => self.open_remote(path, window, cx),
            Then::Preview(path) => self.preview(&path, window, cx),
            Then::PreviewRemote(path) => self.preview_remote(path, window, cx),
            Then::Nothing => {
                let text = format!("{} was added", manifest.name);
                self.notify(Severity::Info, text, NoticeAction::None, cx);
            }
        }
    }

    /// Ends an extension. Its tabs stay and say what is missing.
    fn stop_extension(&mut self, id: &str, cx: &mut Context<Self>) {
        for tab in self.viewed_tabs(Some(id)) {
            if let Some((_, viewer)) = self.shown_with(tab) {
                viewer.update(cx, |v, cx| v.close(cx));
            }
        }
        self.extensions.running.remove(id);
    }

    pub(crate) fn ask_for_extension(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add Extension".into()),
        };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update_in(cx, |this, window, cx| match chosen {
                Ok(Ok(Some(mut folders))) if !folders.is_empty() => {
                    this.add_extension_from(folders.swap_remove(0), window, cx)
                }
                Ok(Err(error)) => {
                    let text = format!("Cannot show the file dialog: {error}");
                    this.notify(Severity::Error, text, NoticeAction::None, cx);
                }
                _ => {}
            });
        })
        .detach();
    }

    pub(crate) fn extension_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(cx.listener(Self::show_extensions))
            .on_action(cx.listener(Self::open_preview))
            .on_action(cx.listener(Self::new_from_extension))
    }
}
