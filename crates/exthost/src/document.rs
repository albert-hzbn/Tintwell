use std::path::PathBuf;

use serde_json::{Value, json};
use text::{Change, Snapshot};

use crate::uri;

/// What extensions were last told about an open file. The editor owns the text itself.
pub struct Document {
    pub path: PathBuf,
    pub language: String,
    pub snapshot: Snapshot,
    pub dirty: bool,
}

impl Document {
    pub fn uri(&self) -> Value {
        uri::from_path(&self.path)
    }

    /// VS Code counts versions from 1.
    pub fn version(&self) -> u64 {
        self.snapshot.version() + 1
    }

    fn line_ending(&self) -> &'static str {
        // The first line break decides, as when VS Code opens a file with few of each.
        let first = self.snapshot.rope().line(0);
        if first.len_chars() >= 2 && first.char(first.len_chars() - 2) == '\r' { "\r\n" } else { "\n" }
    }

    /// `IModelAddedData`
    pub fn added(&self) -> Value {
        let text = self.snapshot.text().replace("\r\n", "\n").replace('\r', "\n");
        json!({
            "uri": self.uri(),
            "versionId": self.version(),
            "lines": text.split('\n').collect::<Vec<_>>(),
            "EOL": self.line_ending(),
            "languageId": self.language,
            "isDirty": self.dirty,
            "isReadonly": false,
            "encoding": "utf8",
        })
    }

    /// Moves to a new version. Returns the `ISerializedModelContentChangedEvent` describing it.
    pub fn change(&mut self, after: Snapshot, changes: &[Change]) -> Value {
        let before = std::mem::replace(&mut self.snapshot, after);
        self.dirty = true;
        let utf16 = |byte| before.rope().char_to_utf16_cu(before.rope().byte_to_char(byte));
        // The host applies changes one after another, so later ones must come first.
        let changes: Vec<_> = changes
            .iter()
            .rev()
            .map(|c| {
                let start = utf16(c.range.start);
                json!({
                    "range": range(&before, c.range.clone()),
                    "rangeOffset": start,
                    "rangeLength": utf16(c.range.end) - start,
                    "text": c.text,
                })
            })
            .collect();
        json!({
            "changes": changes,
            "eol": self.line_ending(),
            "versionId": self.version(),
            "isUndoing": false,
            "isRedoing": false,
            "isFlush": false,
            "isEolChange": false,
        })
    }
}

/// `IRange`, which counts lines and UTF-16 columns from 1.
fn range(snapshot: &Snapshot, bytes: std::ops::Range<usize>) -> Value {
    let start = snapshot.byte_to_utf16(bytes.start);
    let end = snapshot.byte_to_utf16(bytes.end);
    json!({
        "startLineNumber": start.line + 1,
        "startColumn": start.column + 1,
        "endLineNumber": end.line + 1,
        "endColumn": end.column + 1,
    })
}
