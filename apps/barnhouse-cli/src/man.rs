//! Man pages, generated from the clap definition and committed in `docs/man/`.
//! Regenerate with `BARNHOUSE_UPDATE_MAN=1 cargo test -p barnhouse-cli man`;
//! a test fails when the committed pages are stale. The release workflow copies
//! the directory into each archive, so no binary has to run to produce them.

use clap::CommandFactory;

use crate::cli::Cli;

/// File name and content of every page: `barnhouse.1`, `barnhouse-memory.1`,
/// `barnhouse-memory-propose.1`, ... The version is left out so a release bump
/// does not make the pages stale.
pub fn pages() -> Vec<(String, Vec<u8>)> {
    let mut cmd = Cli::command();
    cmd.build();
    let version = env!("CARGO_PKG_VERSION");
    let mut out = Vec::new();
    collect(&cmd, "barnhouse", version, &mut out);
    out
}

fn collect(cmd: &clap::Command, name: &str, version: &str, out: &mut Vec<(String, Vec<u8>)>) {
    let mut page = Vec::new();
    let titled = cmd.clone().name(name.to_owned());
    // Writing into a Vec cannot fail.
    if clap_mangen::Man::new(titled).render(&mut page).is_ok() {
        let text = String::from_utf8_lossy(&page).replace(version, "");
        out.push((format!("{name}.1"), text.into_bytes()));
    }
    for sub in cmd.get_subcommands().filter(|s| !s.is_hide_set()) {
        if sub.get_name() == "help" {
            continue;
        }
        collect(sub, &format!("{name}-{}", sub.get_name()), version, out);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/man")
    }

    #[test]
    fn committed_man_pages_are_current() {
        let pages = pages();
        let dir = dir();
        if std::env::var_os("BARNHOUSE_UPDATE_MAN").is_some() {
            std::fs::create_dir_all(&dir).unwrap();
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|e| e == "1") {
                    std::fs::remove_file(path).unwrap();
                }
            }
            for (name, content) in &pages {
                std::fs::write(dir.join(name), content).unwrap();
            }
        }
        for (name, content) in &pages {
            let committed = std::fs::read(dir.join(name)).unwrap_or_default();
            assert!(
                committed == *content,
                "docs/man/{name} is stale; rerun with BARNHOUSE_UPDATE_MAN=1 cargo test -p barnhouse-cli man"
            );
        }
        let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".1"))
            .collect();
        on_disk.sort();
        let mut expected: Vec<String> = pages.iter().map(|(n, _)| n.clone()).collect();
        expected.sort();
        assert_eq!(
            on_disk, expected,
            "docs/man has pages the CLI no longer has"
        );
        assert!(expected.contains(&"barnhouse.1".to_owned()));
    }

    #[test]
    fn pages_do_not_carry_the_version() {
        for (name, content) in pages() {
            assert!(
                !String::from_utf8_lossy(&content).contains(env!("CARGO_PKG_VERSION")),
                "{name}"
            );
        }
    }
}
