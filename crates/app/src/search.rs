//! Finds text in all files of a folder, away from the window.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

use editor::Query;
use futures::channel::mpsc::UnboundedSender;
use text::Snapshot;

/// Beyond this, the search ends and says so.
pub const LIMIT: usize = 10_000;
/// Larger files are rarely written by people.
const MAX_BYTES: u64 = 10_000_000;
/// How many files each thread gets at once, about.
const FILES: usize = 32;
/// How much of a line is shown, in letters before the match and in all.
const BEFORE: usize = 40;
const SHOWN: usize = 240;

/// A place that was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Counted from 0.
    pub line: usize,
    /// In bytes of the line. It ends with the line at the latest.
    pub columns: Range<usize>,
    /// The line, or the part of it around the match, and where the match is in that.
    pub shown: String,
    pub marked: Range<usize>,
}

/// What was found in one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    /// Its path within the folder.
    pub name: String,
    pub hits: Vec<Hit>,
}

/// What to look through.
pub struct Job {
    pub folder: PathBuf,
    pub query: Query,
    /// Also files and folders whose names start with a dot.
    pub hidden: bool,
    /// Texts with changes that are not saved count instead of their files.
    pub open: HashMap<PathBuf, Snapshot>,
}

impl Job {
    /// Sends what it finds, file by file in the order of the tree. Ends early if nobody listens any more.
    /// Files that Git ignores, that are not text or that cannot be read are left out.
    pub fn run(self, found: UnboundedSender<Found>) {
        let mut left = LIMIT;
        // Open files have their real paths.
        let folder = self.folder.canonicalize().unwrap_or_else(|_| self.folder.clone());
        let files = ignore::WalkBuilder::new(&folder)
            .hidden(!self.hidden)
            .filter_entry(|entry| entry.file_name() != ".git")
            .sort_by_file_name(|a, b| a.cmp(b))
            .build();
        let is_file = |entry: &ignore::DirEntry| entry.file_type().is_some_and(|kind| kind.is_file());
        let mut paths = files.flatten().filter(is_file).map(ignore::DirEntry::into_path);
        let threads = thread::available_parallelism().map_or(1, usize::from);
        loop {
            // A few files for each thread, so that the first places show up soon and in order.
            let batch: Vec<_> = paths.by_ref().take(threads * FILES).collect();
            if batch.is_empty() {
                return;
            }
            for (path, mut hits) in self.search_all(batch, threads) {
                hits.truncate(left);
                left -= hits.len();
                let name = path.strip_prefix(&folder).unwrap_or(&path).to_string_lossy().into_owned();
                if left == 0 && hits.is_empty() || found.unbounded_send(Found { path, name, hits }).is_err() {
                    return;
                }
            }
            if found.is_closed() {
                return;
            }
        }
    }

    /// Those of the files that have matches, in the same order.
    fn search_all(&self, paths: Vec<PathBuf>, threads: usize) -> Vec<(PathBuf, Vec<Hit>)> {
        let next = AtomicUsize::new(0);
        let work = || {
            let mut found = vec![];
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = paths.get(index) else { break found };
                let hits = self.search_one(path);
                if !hits.is_empty() {
                    found.push((index, path.clone(), hits));
                }
            }
        };
        let mut all: Vec<_> = thread::scope(|scope| {
            let running: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
            running.into_iter().flat_map(|thread| thread.join().unwrap_or_default()).collect()
        });
        all.sort_by_key(|(index, ..)| *index);
        all.into_iter().map(|(_, path, hits)| (path, hits)).collect()
    }

    fn search_one(&self, path: &Path) -> Vec<Hit> {
        let text = match self.open.get(path) {
            Some(open) => Some(open.text()),
            None => read(path),
        };
        text.map_or(vec![], |text| hits(&text, &self.query, LIMIT))
    }
}

/// The text of a file, if it is one.
fn read(path: &Path) -> Option<String> {
    let size = fs::metadata(path).ok()?.len();
    if size > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(size as usize);
    // It may be growing.
    File::open(path).ok()?.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
    if bytes.iter().take(8000).any(|byte| *byte == 0) {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    // The editor does not count this mark as text either.
    Some(text.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(text))
}

fn hits(text: &str, query: &Query, limit: usize) -> Vec<Hit> {
    let (mut line, mut start) = (0, 0);
    let mut hits = vec![];
    for range in query.find_in(text, limit) {
        // Matches are in order, so that lines are counted once.
        let passed = &text[start..range.start];
        line += passed.matches('\n').count();
        start = passed.rfind('\n').map_or(start, |at| start + at + 1);
        let content = text[start..].split('\n').next().unwrap_or_default().trim_end_matches('\r');
        let from = (range.start - start).min(content.len());
        let columns = from..(range.end - start).clamp(from, content.len());
        let (shown, marked) = part(content, &columns);
        hits.push(Hit { line, columns, shown, marked });
    }
    hits
}

/// The part of a line that is shown, and where the match is in it.
fn part(line: &str, columns: &Range<usize>) -> (String, Range<usize>) {
    let indent = line.len() - line.trim_start().len();
    let before = line[..columns.start].char_indices().rev().nth(BEFORE).map_or(0, |(at, _)| at);
    let start = before.max(indent.min(columns.start));
    let end = line[start..].char_indices().nth(SHOWN).map_or(line.len(), |(at, _)| start + at);
    let mark = if before > indent { "…" } else { "" };
    // Each of these takes one byte before and after.
    let shown = mark.to_owned() + &line[start..end].replace(|c: char| c.is_ascii_control(), " ");
    let place = |at: usize| at.min(end) - start + mark.len();
    (shown, place(columns.start)..place(columns.end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor::SearchOptions;
    use futures::{StreamExt, channel::mpsc, executor::block_on};
    use text::Buffer;

    fn query(wanted: &str) -> Query {
        Query::new(wanted, SearchOptions::default()).unwrap().unwrap()
    }

    #[test]
    fn lines_and_columns_are_right() {
        let found = hits("one\r\n\ttwo öne\n\none", &query("ne"), 100);
        let places: Vec<_> = found.iter().map(|hit| (hit.line, hit.columns.clone())).collect();
        assert_eq!(places, [(0, 1..3), (1, 7..9), (3, 1..3)]);
        assert_eq!((found[1].shown.as_str(), found[1].marked.clone()), ("two öne", 6..8));
        assert_eq!(hits("ne ne ne", &query("ne"), 2).len(), 2);
    }

    #[test]
    fn long_lines_are_shown_around_the_match() {
        let line = "ä".repeat(1000) + "here" + &"ö".repeat(1000);
        let found = hits(&line, &query("here"), 100);
        assert_eq!(&found[0].shown[found[0].marked.clone()], "here");
        assert!(found[0].shown.starts_with('…') && found[0].shown.chars().count() <= SHOWN + 1);
        // A match that is longer than what is shown.
        let found = hits(&"x".repeat(5000), &query(&"x".repeat(4000)), 100);
        assert_eq!(found[0].marked, 0..SHOWN);
    }

    /// `FOLDER=folder cargo test --release -p app --lib search -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a folder"]
    fn how_long_a_large_folder_takes() {
        let folder = PathBuf::from(std::env::var("FOLDER").unwrap());
        for wanted in ["zqxjkv", "unsafe impl"] {
            let start = std::time::Instant::now();
            let (sender, found) = mpsc::unbounded();
            Job { folder: folder.clone(), query: query(wanted), hidden: false, open: HashMap::new() }
                .run(sender);
            let found: Vec<Found> = block_on(found.collect());
            let count: usize = found.iter().map(|found| found.hits.len()).sum();
            println!("{wanted}: {count} places in {:.2?}", start.elapsed());
        }
    }

    #[test]
    fn only_texts_that_matter_are_searched() {
        let folder = std::env::temp_dir().join(format!("tintwell-search-{}", std::process::id()));
        for name in [".git", "sub"] {
            fs::create_dir_all(folder.join(name)).unwrap();
        }
        let folder = folder.canonicalize().unwrap();
        let write = |name: &str, content: &[u8]| fs::write(folder.join(name), content).unwrap();
        write(".gitignore", b"ignored.txt\n");
        write(".git/config", b"word");
        write(".hidden", b"word");
        write("a.txt", b"nothing here");
        write("b.txt", "\u{feff}word\nWORD".as_bytes());
        write("binary", b"word\0");
        write("ignored.txt", b"word");
        write("latin", b"word \xff");
        write("sub/c.txt", b"word");
        let look = |hidden| {
            let open = [(folder.join("a.txt"), Buffer::new("a new word").snapshot())].into();
            let (sender, found) = mpsc::unbounded();
            Job { folder: folder.clone(), query: query("word"), hidden, open }.run(sender);
            let found: Vec<Found> = block_on(found.collect());
            found.iter().map(|f| (f.name.replace('\\', "/"), f.hits.len())).collect::<Vec<_>>()
        };
        let expected =
            |all: &[(&str, usize)]| all.iter().map(|(n, c)| (n.to_string(), *c)).collect::<Vec<_>>();
        assert_eq!(look(false), expected(&[("a.txt", 1), ("b.txt", 2), ("sub/c.txt", 1)]));
        assert_eq!(look(true), expected(&[(".hidden", 1), ("a.txt", 1), ("b.txt", 2), ("sub/c.txt", 1)]));
        fs::remove_dir_all(folder).unwrap();
    }
}
