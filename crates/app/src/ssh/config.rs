//! What `~/.ssh/config` says about hosts.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::is_valid_host;
use crate::hosts::Host;

/// A part of an ssh configuration that is for some hosts.
struct Block {
    /// Names and patterns. Empty for `Match`, and for what comes before the first host.
    hosts: Vec<String>,
    options: Vec<(String, String)>,
}

/// The hosts that an ssh configuration names, following its includes.
pub fn known_hosts(config: &Path) -> Vec<String> {
    let mut hosts: Vec<String> = vec![];
    for host in blocks(config).into_iter().flat_map(|block| block.hosts) {
        if !is_pattern(&host) && is_valid_host(&host) && !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

/// What an ssh configuration says about a host that it names, to be saved as a host of the editor's own.
/// If it says more than can be saved there, the name stays the address, so that ssh still finds the rest.
pub fn known_host(config: &Path, name: &str) -> Host {
    let mut host = Host::typed(name);
    let mut real_address = None;
    let mut has_more = false;
    for block in blocks(config) {
        if !block.hosts.iter().any(|h| h == name) {
            // These may be for this host as well. Those for every host work for its address too.
            has_more |= block.hosts.iter().any(|h| is_pattern(h) && h != "*");
            has_more |= block.hosts.is_empty() && !block.options.is_empty();
            continue;
        }
        for (key, value) in block.options {
            let place = match key.as_str() {
                "hostname" => &mut real_address,
                "user" => &mut host.user,
                "identityfile" => &mut host.identity_file,
                "proxyjump" => &mut host.proxy_jump,
                "port" => {
                    host.port = host.port.or(value.parse().ok());
                    continue;
                }
                // The editor has its own way for these.
                "connecttimeout" | "serveraliveinterval" | "serveralivecountmax" => continue,
                _ => {
                    has_more = true;
                    continue;
                }
            };
            // As in ssh, the first one counts.
            if place.is_none() {
                *place = Some(value);
            }
        }
    }
    if let Some(address) = real_address.filter(|a| !has_more && !a.contains('%') && is_valid_host(a)) {
        host.address = address;
    }
    host
}

fn is_pattern(host: &str) -> bool {
    host.contains(['*', '?', '!'])
}

fn blocks(config: &Path) -> Vec<Block> {
    let mut blocks = vec![Block { hosts: vec![], options: vec![] }];
    read_config(config, config.parent().unwrap_or(Path::new("")), 0, &mut blocks);
    blocks
}

fn read_config(path: &Path, base: &Path, depth: usize, blocks: &mut Vec<Block>) {
    let Ok(text) = fs::read_to_string(path) else { return };
    for line in text.lines().map(str::trim).filter(|line| !line.starts_with('#')) {
        let is_gap = |c: char| c.is_whitespace() || c == '=';
        let Some((key, value)) = line.split_once(is_gap) else { continue };
        let value = value.trim_matches(is_gap);
        let words = value.split(is_gap).filter(|w| !w.is_empty()).map(|w| w.trim_matches('"'));
        match key.to_lowercase().as_str() {
            "host" => blocks.push(Block { hosts: words.map(str::to_owned).collect(), options: vec![] }),
            "match" => blocks.push(Block { hosts: vec![], options: vec![] }),
            "include" if depth < 8 => {
                for file in words {
                    let file = match file.strip_prefix("~/") {
                        Some(rest) => base.parent().unwrap_or(base).join(rest),
                        None => base.join(file),
                    };
                    for file in matching(&file) {
                        // Its hosts end with it.
                        let last = blocks.last().map(|block| block.hosts.clone()).unwrap_or_default();
                        read_config(&file, base, depth + 1, blocks);
                        blocks.push(Block { hosts: last, options: vec![] });
                    }
                }
            }
            key => {
                let option = (key.to_owned(), value.trim_matches('"').to_owned());
                blocks.last_mut().expect("there is a first one").options.push(option);
            }
        }
    }
}

/// The files that a path with one `*` in its last part stands for.
fn matching(path: &Path) -> Vec<PathBuf> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some((start, end)) = name.split_once('*') else { return vec![path.into()] };
    let entries = path.parent().and_then(|p| fs::read_dir(p).ok()).into_iter().flatten().flatten();
    let fits = |n: &str| n.len() >= start.len() + end.len() && n.starts_with(start) && n.ends_with(end);
    let mut files: Vec<_> =
        entries.filter(|e| fits(&e.file_name().to_string_lossy())).map(|e| e.path()).collect();
    files.sort();
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::Connection;

    #[test]
    fn what_the_configuration_says_about_a_host() {
        let folder = std::env::temp_dir().join(format!("tintwell-known-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let config = folder.join("config");
        fs::write(
            &config,
            "# HostName no\nHost web w2\n  HostName = 10.0.0.5\n\tUser root\n  Port 2200\n  IdentityFile \"~/my key\"\n\
             Include more\n  User late\nHost *\n  ServerAliveInterval 5\n  Compression yes\n",
        )
        .unwrap();
        fs::write(folder.join("more"), "Host proxied\n HostName 1.2.3.4\n User me\n ProxyCommand nc %h\n")
            .unwrap();
        assert_eq!(known_hosts(&config), ["web", "w2", "proxied"]);
        let web = known_host(&config, "web");
        assert_eq!(web.detail(), "root@10.0.0.5:2200");
        assert_eq!((web.name.as_str(), web.identity_file.as_deref()), ("web", Some("~/my key")));
        // ssh has to find the command by the name.
        assert_eq!(known_host(&config, "proxied").destination(), "me@proxied");
        fs::write(&config, "Host web\n HostName a\nHost w*\n User x\n").unwrap();
        assert_eq!(known_host(&config, "web").destination(), "web");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn hosts_come_from_the_configuration() {
        let folder = std::env::temp_dir().join(format!("tintwell-ssh-config-{}", std::process::id()));
        fs::create_dir_all(folder.join("conf.d")).unwrap();
        fs::write(
            folder.join("config"),
            "Include conf.d/*.conf\nHost web *.internal db\n  User me\nhost=mail\nHost -x\n",
        )
        .unwrap();
        fs::write(folder.join("conf.d/work.conf"), "Host work\n").unwrap();
        assert_eq!(known_hosts(&folder.join("config")), ["work", "web", "db", "mail"]);
        assert!(Connection::new(Path::new("ssh"), Host::typed("-oProxyCommand=evil"), None).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
