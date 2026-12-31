//! Finds out which repository on GitHub a folder belongs to.

use std::path::Path;

use crate::run::git;

#[derive(Clone, Debug, PartialEq)]
pub struct Remote {
    /// What Git calls it, such as `origin`.
    pub name: String,
    pub owner: String,
    pub repository: String,
}

impl Remote {
    /// As `gh` wants it.
    pub fn full(&self) -> String {
        format!("{}/{}", self.owner, self.repository)
    }
}

/// The owner and the name in an address on GitHub.
fn parts(address: &str) -> Option<(String, String)> {
    let path = match address.split_once("://") {
        Some((_, rest)) => {
            let (host, path) = rest.split_once('/')?;
            let host = host.rsplit('@').next()?.split(':').next()?;
            host.eq_ignore_ascii_case("github.com").then_some(path)?
        }
        None => {
            let (host, path) = address.split_once(':')?;
            host.rsplit('@').next()?.eq_ignore_ascii_case("github.com").then_some(path)?
        }
    };
    let path = path.trim_matches('/');
    let (owner, name) = path.strip_suffix(".git").unwrap_or(path).split_once('/')?;
    let is_fine = |part: &str| {
        let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        !part.is_empty() && !part.starts_with('-') && part.chars().all(fits)
    };
    (is_fine(owner) && is_fine(name)).then(|| (owner.to_owned(), name.to_owned()))
}

/// All places on GitHub that the settings of a repository name, the one that others work on first. `gh` has the
/// same order.
fn sorted(settings: &str) -> Vec<Remote> {
    let mut chosen = None;
    let mut all = vec![];
    for line in settings.lines() {
        let Some((key, value)) = line.split_once(' ') else { continue };
        let Some(key) = key.strip_prefix("remote.") else { continue };
        if let Some(name) = key.strip_suffix(".gh-resolved").filter(|_| value == "base") {
            chosen = Some(name.to_owned());
        } else if let Some(name) = key.strip_suffix(".url")
            && let Some((owner, repository)) = parts(value)
        {
            all.push(Remote { name: name.to_owned(), owner, repository });
        }
    }
    all.sort_by_key(|remote| match remote.name.as_str() {
        name if chosen.as_deref() == Some(name) => 0,
        "upstream" => 1,
        "github" => 2,
        "origin" => 3,
        _ => 4,
    });
    all
}

pub fn remotes(folder: &Path) -> Result<Vec<Remote>, String> {
    let settings = git(folder, &["config", "--get-regexp", r"^remote\."]).unwrap_or_default();
    let all = sorted(&settings);
    if all.is_empty() { Err("This folder has no repository on GitHub".into()) } else { Ok(all) }
}

/// The branch that the folder is on.
pub fn branch(folder: &Path) -> Result<String, String> {
    git(folder, &["symbolic-ref", "--short", "--quiet", "HEAD"])
        .map_err(|_| "This folder is on no branch. Make one in the terminal: git switch -c NAME".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_all_kinds() {
        let expected = Some(("me".to_owned(), "a.b".to_owned()));
        for address in [
            "https://github.com/me/a.b.git",
            "https://name:key@GitHub.com/me/a.b/",
            "git@github.com:me/a.b.git",
            "ssh://git@github.com:22/me/a.b",
        ] {
            assert_eq!(parts(address), expected, "{address}");
        }
        for address in [
            "https://github.com.evil.org/me/a",
            "https://gitlab.com/me/a",
            "/home/me/a",
            "https://github.com/me",
            "https://github.com/--repo/a",
            "https://github.com/me/a/b",
        ] {
            assert_eq!(parts(address), None, "{address}");
        }
    }

    #[test]
    fn the_repository_that_others_work_on_comes_first() {
        let origin = "remote.origin.url git@github.com:me/a.git\nremote.origin.fetch +refs/heads/*:x\n";
        let upstream = "remote.upstream.url https://github.com/them/a\n";
        let names = |text: String| sorted(&text).iter().map(Remote::full).collect::<Vec<_>>();
        assert_eq!(names(format!("{origin}{upstream}")), ["them/a", "me/a"]);
        let chosen = "remote.origin.gh-resolved base\n";
        assert_eq!(names(format!("{origin}{upstream}{chosen}")), ["me/a", "them/a"]);
        assert!(names("remote.origin.url /a/b\n".into()).is_empty());
    }
}
