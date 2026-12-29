// Changed for Tintwell, see CHANGES.md in the folder of this crate.
use std::{
    fs::File,
    io::{ErrorKind, Write},
    os::fd::{AsRawFd, BorrowedFd, OwnedFd},
    sync::{Arc, Mutex},
};

use calloop::{LoopHandle, PostAction};
use filedescriptor::{FileDescriptor, Pipe};
use strum::IntoEnumIterator;
use wayland_client::{Connection, protocol::wl_data_offer::WlDataOffer};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1;

use crate::linux::platform::{PIPE_READ_TIMEOUT, read_fd_with_timeout};
use gpui::{ClipboardEntry, ClipboardItem, Image, ImageFormat, hash};

/// Text mime types that we'll offer to other programs.
pub(crate) const TEXT_MIME_TYPES: [&str; 3] =
    ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
pub(crate) const FILE_LIST_MIME_TYPE: &str = "text/uri-list";

/// Text mime types that we'll accept from other programs.
pub(crate) const ALLOWED_TEXT_MIME_TYPES: [&str; 2] = ["text/plain;charset=utf-8", "UTF8_STRING"];

/// Gets what was copied. It may take as long as the program that it comes from.
pub(crate) type Reading = Box<dyn FnOnce() -> Option<ClipboardItem> + Send>;

/// What an offer of another program turned out to be.
type Cache = Arc<Mutex<Option<Arc<ClipboardItem>>>>;

/// Copying this many bytes takes less time than handing it to another thread is worth.
const QUICK: usize = 1_000_000;

pub(crate) struct Clipboard {
    connection: Connection,
    loop_handle: LoopHandle<'static, ()>,
    self_mime: String,

    // Internal clipboard
    contents: Option<Arc<ClipboardItem>>,
    primary_contents: Option<Arc<ClipboardItem>>,

    // External clipboard
    cached_read: Cache,
    current_offer: Option<DataOffer<WlDataOffer>>,
    cached_primary_read: Cache,
    current_primary_offer: Option<DataOffer<ZwpPrimarySelectionOfferV1>>,
}

pub(crate) trait ReceiveData {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>);
}

impl ReceiveData for WlDataOffer {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>) {
        self.receive(mime_type, fd);
    }
}

impl ReceiveData for ZwpPrimarySelectionOfferV1 {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>) {
        self.receive(mime_type, fd);
    }
}

#[derive(Clone, Debug)]
/// Wrapper for `WlDataOffer` and `ZwpPrimarySelectionOfferV1`, used to help track mime types.
pub(crate) struct DataOffer<T: ReceiveData> {
    pub inner: T,
    mime_types: Vec<String>,
}

impl<T: ReceiveData> DataOffer<T> {
    pub fn new(offer: T) -> Self {
        Self {
            inner: offer,
            mime_types: Vec::new(),
        }
    }

    pub fn add_mime_type(&mut self, mime_type: String) {
        self.mime_types.push(mime_type)
    }

    fn has_mime_type(&self, mime_type: &str) -> bool {
        self.mime_types.iter().any(|t| t == mime_type)
    }

    /// Asks the other program for its data, and returns where that will arrive.
    fn request(&self, connection: &Connection, mime_type: &str) -> Option<FileDescriptor> {
        let pipe = Pipe::new()
            .inspect_err(|err| log::error!("error creating clipboard pipe: {err:?}"))
            .ok()?;
        self.inner.receive_data(mime_type.to_string(), unsafe {
            BorrowedFd::borrow_raw(pipe.write.as_raw_fd())
        });
        connection
            .flush()
            .inspect_err(|err| log::error!("error asking for the clipboard: {err:?}"))
            .ok()?;
        Some(pipe.read)
    }

    fn start_reading(&self, connection: &Connection) -> Option<Reading> {
        let text = self
            .mime_types
            .iter()
            .find(|mime_type| ALLOWED_TEXT_MIME_TYPES.contains(&mime_type.as_str()));
        if let Some(mime_type) = text {
            let fd = self.request(connection, mime_type)?;
            return Some(Box::new(move || read_text(fd)));
        }
        let format = ImageFormat::iter().find(|format| self.has_mime_type(format.mime_type()))?;
        let fd = self.request(connection, format.mime_type())?;
        Some(Box::new(move || {
            let bytes = read_bytes(fd)?;
            let id = hash(&bytes);
            Some(ClipboardItem {
                entries: vec![ClipboardEntry::Image(Image { format, bytes, id })],
            })
        }))
    }
}

fn read_bytes(fd: FileDescriptor) -> Option<Vec<u8>> {
    read_fd_with_timeout(fd, PIPE_READ_TIMEOUT)
        .inspect_err(|err| log::error!("error reading clipboard pipe: {err:?}"))
        .ok()
}

fn read_text(fd: FileDescriptor) -> Option<ClipboardItem> {
    let text = String::from_utf8(read_bytes(fd)?)
        .inspect_err(|err| log::error!("Failed to convert clipboard content to UTF-8: {err}"))
        .ok()?;
    // Normalize the text to unix line endings, otherwise
    // copying from eg: firefox inserts a lot of blank
    // lines, and that is super annoying.
    Some(ClipboardItem::new_string(text.replace("\r\n", "\n")))
}

fn size(item: &ClipboardItem) -> usize {
    let sizes = item.entries.iter().map(|entry| match entry {
        ClipboardEntry::String(string) => string.text.len(),
        ClipboardEntry::Image(image) => image.bytes.len(),
        ClipboardEntry::ExternalPaths(_) => 0,
    });
    sizes.sum()
}

/// The text of an item, without a copy of it where there is only one.
struct SharedText {
    item: Arc<ClipboardItem>,
    joined: Option<String>,
}

impl SharedText {
    fn new(item: &Arc<ClipboardItem>) -> Option<Self> {
        let joined = match item.entries.as_slice() {
            [ClipboardEntry::String(_)] => None,
            _ => Some(item.text()?),
        };
        let item = item.clone();
        Some(Self { item, joined })
    }
}

impl AsRef<[u8]> for SharedText {
    fn as_ref(&self) -> &[u8] {
        match (&self.joined, self.item.entries.first()) {
            (Some(text), _) => text.as_bytes(),
            (None, Some(ClipboardEntry::String(string))) => string.text.as_bytes(),
            _ => &[],
        }
    }
}

impl Clipboard {
    pub fn new(connection: Connection, loop_handle: LoopHandle<'static, ()>) -> Self {
        Self {
            connection,
            loop_handle,
            self_mime: format!("pid/{}", std::process::id()),

            contents: None,
            primary_contents: None,

            cached_read: Cache::default(),
            current_offer: None,
            cached_primary_read: Cache::default(),
            current_primary_offer: None,
        }
    }

    pub fn set(&mut self, item: ClipboardItem) {
        self.contents = Some(Arc::new(item));
    }

    pub fn set_primary(&mut self, item: ClipboardItem) {
        self.primary_contents = Some(Arc::new(item));
    }

    pub fn set_offer(&mut self, data_offer: Option<DataOffer<WlDataOffer>>) {
        self.cached_read = Cache::default();
        self.current_offer = data_offer;
    }

    pub fn set_primary_offer(&mut self, data_offer: Option<DataOffer<ZwpPrimarySelectionOfferV1>>) {
        self.cached_primary_read = Cache::default();
        self.current_primary_offer = data_offer;
    }

    pub fn self_mime(&self) -> String {
        self.self_mime.clone()
    }

    pub fn send(&self, _mime_type: String, fd: OwnedFd) {
        if let Some(text) = self.contents.as_ref().and_then(SharedText::new) {
            self.send_bytes(fd, text);
        }
    }

    pub fn send_primary(&self, _mime_type: String, fd: OwnedFd) {
        if let Some(text) = self
            .primary_contents
            .as_ref()
            .and_then(SharedText::new)
        {
            self.send_bytes(fd, text);
        }
    }

    pub fn read(&mut self) -> Option<ClipboardItem> {
        let (reading, _) = self.start_reading()?;
        reading()
    }

    pub fn read_primary(&mut self) -> Option<ClipboardItem> {
        let (reading, _) = self.start_reading_primary()?;
        reading()
    }

    /// Asks for what was copied. Returns what gets it, on any thread, and whether that is quick.
    pub fn start_reading(&self) -> Option<(Reading, bool)> {
        let offer = self.current_offer.as_ref()?;
        self.start(offer, &self.contents, &self.cached_read)
    }

    /// The same for the primary selection.
    pub fn start_reading_primary(&self) -> Option<(Reading, bool)> {
        let offer = self.current_primary_offer.as_ref()?;
        self.start(offer, &self.primary_contents, &self.cached_primary_read)
    }

    fn start<T: ReceiveData>(
        &self,
        offer: &DataOffer<T>,
        own: &Option<Arc<ClipboardItem>>,
        cache: &Cache,
    ) -> Option<(Reading, bool)> {
        let known = match offer.has_mime_type(&self.self_mime) {
            true => Some(own.clone()?),
            false => cache.lock().unwrap().clone(),
        };
        if let Some(item) = known {
            let is_quick = size(&item) <= QUICK;
            return Some((Box::new(move || Some((*item).clone())), is_quick));
        }
        // The request is sent now, while the offer is valid. Only its answer is waited for elsewhere.
        let reading = offer.start_reading(&self.connection)?;
        // Belongs to this offer. The next one gets a cache of its own.
        let cache = cache.clone();
        let read = move || {
            let item = Arc::new(reading()?);
            *cache.lock().unwrap() = Some(item.clone());
            Some((*item).clone())
        };
        Some((Box::new(read), false))
    }

    pub fn send_bytes(&self, fd: OwnedFd, bytes: impl AsRef<[u8]> + 'static) {
        let mut written = 0;
        self.loop_handle
            .insert_source(
                calloop::generic::Generic::new(
                    File::from(fd),
                    calloop::Interest::WRITE,
                    calloop::Mode::Level,
                ),
                move |_, file, _| {
                    let bytes = bytes.as_ref();
                    let file = unsafe { file.get_mut() };
                    loop {
                        match file.write(&bytes[written..]) {
                            Ok(n) if written + n == bytes.len() => {
                                written += n;
                                break Ok(PostAction::Remove);
                            }
                            Ok(n) => written += n,
                            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                                break Ok(PostAction::Continue);
                            }
                            Err(_) => break Ok(PostAction::Remove),
                        }
                    }
                },
            )
            .unwrap();
    }
}
