//! File access on behalf of extensions (`MainThreadFileSystem`).

use std::{
    fs::{self, Metadata},
    io::{self, ErrorKind},
    path::Path,
    sync::mpsc::{self, Sender},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use crate::{Arg, connection::Answer, uri};

type Job = (String, Vec<Arg>, Answer);

/// Does the work on its own thread, in order, so that a slow disk does not hold up the protocol.
#[derive(Clone)]
pub(crate) struct Files(Sender<Job>);

impl Files {
    pub fn new() -> Files {
        let (sender, jobs) = mpsc::channel::<Job>();
        thread::Builder::new()
            .name("exthost-files".into())
            .spawn(move || {
                for (method, args, answer) in jobs {
                    match run(&method, &args) {
                        Ok(value) => answer.ok(value),
                        Err(error) => answer.error(error_code(&error), error.to_string()),
                    }
                }
            })
            .expect("could not start a thread");
        Files(sender)
    }

    pub fn handles(method: &str) -> bool {
        const METHODS: [&str; 8] =
            ["$stat", "$readdir", "$readFile", "$writeFile", "$rename", "$copy", "$mkdir", "$delete"];
        METHODS.contains(&method)
    }

    pub fn call(&self, method: &str, args: Vec<Arg>, answer: Answer) {
        let _ = self.0.send((method.into(), args, answer));
    }
}

fn run(method: &str, args: &[Arg]) -> io::Result<Arg> {
    let json = |i: usize| args.get(i).map_or(&Value::Null, Arg::json);
    let path = |i: usize| {
        let scheme = || json(i)["scheme"].as_str().unwrap_or("?").to_owned();
        uri::to_path(json(i)).ok_or_else(|| {
            io::Error::new(ErrorKind::Unsupported, format!("ENOPRO: no file system for {}:", scheme()))
        })
    };
    let target = path(0)?;
    match method {
        "$stat" => {
            let own = fs::symlink_metadata(&target)?;
            let link = own.is_symlink();
            // A dangling link still has a size and dates of its own.
            let metadata = if link { fs::metadata(&target).unwrap_or(own) } else { own };
            Ok(stat(&metadata, link).into())
        }
        "$readdir" => {
            let mut entries = vec![];
            for entry in fs::read_dir(&target)? {
                let entry = entry?;
                let link = entry.file_type()?.is_symlink();
                let kind = fs::metadata(entry.path()).map_or(0, |m| file_type(&m));
                entries.push(json!([entry.file_name().to_string_lossy(), kind | (link as u32) << 6]));
            }
            Ok(entries.into())
        }
        "$readFile" => Ok(Arg::Buffer(fs::read(&target)?)),
        "$writeFile" => {
            let Some(Arg::Buffer(content)) = args.get(1) else {
                return Err(io::Error::new(ErrorKind::InvalidInput, "no content"));
            };
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&target, content)?;
            Ok(Arg::Undefined)
        }
        "$mkdir" => fs::create_dir_all(&target).map(|()| Arg::Undefined),
        "$rename" | "$copy" => {
            let to = path(1)?;
            if fs::symlink_metadata(&to).is_ok() && json(2)["overwrite"] != true {
                return Err(ErrorKind::AlreadyExists.into());
            }
            if method == "$rename" {
                fs::rename(&target, &to)?
            } else {
                copy(&target, &to)?
            }
            Ok(Arg::Undefined)
        }
        "$delete" => {
            let options = json(1);
            if options["useTrash"] == true {
                // Deleting for good is not what was asked for.
                return Err(io::Error::new(
                    ErrorKind::Unsupported,
                    "moving to the trash is not supported yet",
                ));
            }
            if !fs::symlink_metadata(&target)?.is_dir() {
                fs::remove_file(&target)?;
            } else if options["recursive"] == true {
                fs::remove_dir_all(&target)?;
            } else {
                fs::remove_dir(&target)?;
            }
            Ok(Arg::Undefined)
        }
        _ => unreachable!("Files::handles lists every method"),
    }
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if !fs::metadata(from)?.is_dir() {
        return fs::copy(from, to).map(drop);
    }
    // List first: the target may be inside the source.
    let entries = fs::read_dir(from)?.collect::<io::Result<Vec<_>>>()?;
    fs::create_dir_all(to)?;
    entries.iter().try_for_each(|entry| copy(&entry.path(), &to.join(entry.file_name())))
}

/// `FileType`, without the symbolic link bit.
fn file_type(metadata: &Metadata) -> u32 {
    if metadata.is_file() {
        1
    } else if metadata.is_dir() {
        2
    } else {
        0
    }
}

fn stat(metadata: &Metadata, link: bool) -> Value {
    let millis = |time: io::Result<SystemTime>| {
        time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
    };
    json!({
        "type": file_type(metadata) | (link as u32) << 6,
        "size": metadata.len(),
        "mtime": millis(metadata.modified()),
        "ctime": millis(metadata.created()),
    })
}

/// `FileSystemProviderErrorCode`, which extensions test for.
fn error_code(error: &io::Error) -> &'static str {
    match error.kind() {
        ErrorKind::NotFound => "EntryNotFound",
        ErrorKind::AlreadyExists => "EntryExists",
        ErrorKind::NotADirectory => "EntryNotADirectory",
        ErrorKind::IsADirectory => "EntryIsADirectory",
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => "NoPermissions",
        ErrorKind::Unsupported => "Unavailable",
        _ => "Unknown",
    }
}
