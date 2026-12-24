//! Creating, renaming, copying and deleting files and folders on a host.

use super::{Connection, Result, SshError, files::text_of};

/// Ends the script if `$q` is taken, also by a link that leads nowhere.
const FREE: &str = "if [ -e \"$q\" ] || [ -L \"$q\" ]; then echo taken; exit; fi;";

impl Connection {
    /// Runs a script that says `done`, or `taken` if it would replace something.
    fn change(&self, script: &str, args: &[&str], input: Option<Vec<u8>>) -> Result<()> {
        match text_of(self.run(script, args, input)?)?.trim_end() {
            "done" => Ok(()),
            "taken" => Err(SshError::Exists),
            other => Err(SshError::Failed(format!("unexpected answer: {other}"))),
        }
    }

    pub fn is_folder(&self, path: &str) -> Result<bool> {
        let script = "if [ -d \"$1\" ]; then echo folder; else echo file; fi";
        Ok(text_of(self.ask(script, &[path])?)?.trim_end() == "folder")
    }

    pub fn create_folder(&self, path: &str) -> Result<()> {
        self.change(&format!("q=$1; {FREE} mkdir -- \"$q\" && echo done"), &[path], None)
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.change(&format!("q=$2; {FREE} mv -- \"$1\" \"$q\" && echo done"), &[from, to], None)
    }

    /// Copies on the host itself, so that nothing travels.
    pub fn copy(&self, from: &str, to: &str) -> Result<()> {
        self.change(&format!("q=$2; {FREE} cp -Rp -- \"$1\" \"$q\" && echo done"), &[from, to], None)
    }

    pub fn delete(&self, path: &str) -> Result<()> {
        if !can_go(path) {
            return Err(SshError::Failed("this cannot be deleted".into()));
        }
        self.change("rm -rf -- \"$1\" && echo done", &[path], None)
    }

    /// Writes a file that is not there yet, and moves it into place after all of it arrived.
    pub fn write_new(&self, path: &str, content: Vec<u8>, runs: bool) -> Result<()> {
        let script = format!(
            "q=$1; {FREE} t=\"$q.$$.tmp\"; trap 'rm -f -- \"$t\"' EXIT; trap 'exit 1' HUP INT TERM; \
             cat >\"$t\" || exit 1; n=$(wc -c <\"$t\"); \
             if [ \"$((n))\" != \"$2\" ]; then echo 'the connection broke while copying' >&2; exit 1; fi; \
             if [ \"$3\" = runs ]; then chmod +x -- \"$t\"; fi; mv -- \"$t\" \"$q\" && echo done"
        );
        let length = content.len().to_string();
        self.change(&script, &[path, &length, if runs { "runs" } else { "" }], Some(content))
    }
}

/// Whether this names something inside of a folder, by its whole path. Everything else is a mistake.
pub(crate) fn can_go(path: &str) -> bool {
    let mut parts = path.split('/').filter(|part| !part.is_empty());
    path.starts_with('/') && parts.clone().count() > 1 && parts.all(|part| part != "." && part != "..")
}

#[cfg(test)]
mod tests {
    use super::can_go;

    /// Only the function is asked. Nothing is deleted here.
    #[test]
    fn whole_computers_are_not_deleted() {
        for path in ["", "/", "//", "/home", "/home/", "~", "a/b", "/home/me/..", "/home/./me"] {
            assert!(!can_go(path), "{path}");
        }
        assert!(can_go("/home/me") && can_go("/home/me/a file"));
    }
}
