//! `barnhouse` CLI entry point. This adapter parses arguments, calls
//! application services and renders results; it contains no business logic.

mod agent_commands;
mod check_commands;
mod cli;
mod commands;
mod config_commands;
mod context_commands;
mod db_commands;
mod exit;
mod index_commands;
mod knowledge_commands;
#[cfg(test)]
mod man;
mod memory_commands;
mod output;
mod render;
mod repo_commands;
mod setup_commands;
mod trust_commands;

use std::process::ExitCode;

use barnhouse_repositories::GitCli;
use clap::Parser;

use crate::cli::Cli;
use crate::output::Output;

fn main() -> ExitCode {
    // `barnhouse` alone in a terminal: a short guide instead of usage text.
    if std::env::args_os().len() == 1 && std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        print!("{}", first_run_guide());
        return ExitCode::SUCCESS;
    }
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            // With `--json`, scripts expect the error envelope, not clap's text.
            // `--help` and `--version` are not errors and print as usual.
            let json = std::env::args_os()
                .skip(1)
                .take_while(|a| a != "--")
                .any(|a| a == "--json");
            if e.use_stderr() && json {
                let err = barnhouse_application::AppError::InvalidInput(
                    e.render()
                        .to_string()
                        .trim()
                        .trim_start_matches("error: ")
                        .to_owned(),
                );
                Output::new(true, false).error(&err);
                return exit::for_error(&err).into();
            }
            e.exit()
        }
    };
    let verbosity =
        barnhouse_observability::Verbosity::from_flags(cli.global.quiet, cli.global.verbose);
    let log_format = if cli.global.json {
        barnhouse_observability::LogFormat::Json
    } else {
        barnhouse_observability::LogFormat::Human
    };
    barnhouse_observability::init(verbosity, log_format);

    // stdout carries only protocol messages while serving MCP or a hook.
    let mcp = matches!(
        cli.command,
        cli::Command::Mcp(_)
            | cli::Command::Hooks(cli::HooksCommand::ClaudeCode(cli::ClaudeCodeCommand::Run))
    );
    let out = Output::new(cli.global.json && !mcp, cli.global.quiet);
    match commands::run(&cli, &out, &git_for(&cli)) {
        Ok(code) => code.into(),
        Err(err) => {
            out.error(&err);
            exit::for_error(&err).into()
        }
    }
}

/// The Git handle of this process. The hook runs a refresh and a check at
/// the same moment, with the agent waiting: they share one `git status`
/// (see [`GitCli::reusing_status`]).
fn git_for(cli: &Cli) -> GitCli {
    let hook = matches!(
        cli.command,
        cli::Command::Hooks(cli::HooksCommand::ClaudeCode(cli::ClaudeCodeCommand::Run))
    );
    if hook {
        GitCli::new().reusing_status()
    } else {
        GitCli::new()
    }
}

/// What to do next, depending on where the user is.
fn first_run_guide() -> String {
    let here = std::env::current_dir().ok();
    guide_for(here.as_deref(), &trust_commands::load_trust())
}

/// [`first_run_guide`] for a directory and a trust record.
fn guide_for(here: Option<&std::path::Path>, trust: &barnhouse_workspace::TrustList) -> String {
    use barnhouse_workspace::{WorkspaceError, WorkspaceLayout};
    let found = here.map(|d| WorkspaceLayout::discover_trusted(d, trust));
    let mut s =
        String::from("Barnhouse: memory, context and session continuity for coding agents.\n\n");
    match found {
        // A workspace is there but is not used: say why, and how to fix it.
        Some(Err(WorkspaceError::NotTrusted { root, .. })) => {
            s.push_str(&format!(
                "Workspace found at {} (not trusted on this computer): review its \
                 .barnhouse/config.toml, then run `barnhouse workspace trust`\n",
                trust_commands::shown(&root)
            ));
        }
        Some(Err(e @ WorkspaceError::NotOwned { .. })) => {
            s.push_str(&format!("{e}\n"));
        }
        Some(Err(_)) | None => s.push_str(
            "Get started (in the directory that holds your repositories):\n\
             \n  barnhouse init                      create a workspace here\
             \n  barnhouse repo add <path>           register each repository\
             \n  barnhouse index                     index them\
             \n  barnhouse setup claude-code         connect an agent (shows the change first;\
             \n                                      also cursor, codex, gemini, opencode)\
             \n  barnhouse doctor                    check everything\n",
        ),
        Some(Ok(l)) => {
            let repos = barnhouse_config::load(&l.config_path())
                .map(|c| c.repositories.len())
                .unwrap_or(0);
            s.push_str(&format!(
                "Workspace: {} ({repos} repositories)\n\n",
                l.root().display()
            ));
            if repos == 0 {
                s.push_str("  barnhouse repo add <path>           register a repository\n");
            }
            s.push_str(
                "  barnhouse index status              is the index current?\
                 \n  barnhouse setup claude-code         connect an agent (also cursor, codex, gemini, opencode)\
                 \n  barnhouse memory search             approved team knowledge\
                 \n  barnhouse ui                        dashboard\
                 \n  barnhouse doctor                    check everything\n",
            );
        }
    }
    s.push_str("\nAll commands: barnhouse --help\n");
    s
}

#[cfg(test)]
mod tests {
    use barnhouse_domain::ports::GitInspector;
    use clap::Parser;

    use super::*;
    use barnhouse_testkit::git;

    /// Looks at a repository, adds an untracked file, then looks twice more
    /// through clones (as separate services would): the paths seen each time.
    fn looks(args: &[&str]) -> [Vec<String>; 3] {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("r");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        std::fs::write(repo.join("a.txt"), "a").unwrap();
        git(&repo, &["add", "a.txt"]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        let handle = git_for(&Cli::try_parse_from(args).unwrap());
        let seen = |g: &GitCli| g.working_state(&repo).unwrap().paths;
        let first = seen(&handle);
        std::fs::write(repo.join("b.txt"), "b").unwrap();
        [first, seen(&handle.clone()), seen(&handle.clone())]
    }

    #[test]
    fn the_hook_shares_one_git_status_across_its_services() {
        // The second look reuses the first status; the third asks Git again.
        let [first, second, third] = looks(&["barnhouse", "hooks", "claude-code", "run"]);
        assert!(first.is_empty());
        assert!(second.is_empty(), "reused: {second:?}");
        assert_eq!(third, ["b.txt"]);
    }

    #[test]
    fn the_first_run_guide_names_a_workspace_that_is_not_trusted() {
        use barnhouse_workspace::{TrustStore, WorkspaceLayout};
        let tmp = tempfile::tempdir().unwrap();
        // Windows refuses control characters in directory names (error 123).
        #[cfg(unix)]
        let name = "hostile\u{1b}[31m\nname";
        #[cfg(not(unix))]
        let name = "hostile";
        let root = tmp.path().join(name);
        std::fs::create_dir(&root).unwrap();
        let layout = WorkspaceLayout::at(&root).unwrap();
        let cfg = barnhouse_config::Config::new(&"w".parse().unwrap(), "W");
        layout.create_dirs(&cfg).unwrap();
        layout
            .write_config_new(&barnhouse_config::to_toml_string(&cfg).unwrap())
            .unwrap();
        let store = TrustStore::at(tmp.path().join("trust"));

        let untrusted = guide_for(Some(&root), &store.load().0);
        assert!(
            untrusted.contains("(not trusted on this computer)")
                && untrusted.contains("barnhouse workspace trust"),
            "{untrusted}"
        );
        assert!(!untrusted.contains('\u{1b}'), "{untrusted:?}");
        assert!(!untrusted.contains("barnhouse init"), "{untrusted}");

        store.add(layout.root()).unwrap();
        let trusted = guide_for(Some(&root), &store.load().0);
        assert!(trusted.contains("Workspace: "), "{trusted}");
        assert!(!trusted.contains("not trusted"), "{trusted}");

        // Nothing found: the getting-started guide.
        let nothing = tempfile::tempdir().unwrap();
        let plain = guide_for(Some(nothing.path()), &store.load().0);
        assert!(plain.contains("barnhouse init"), "{plain}");
    }

    #[test]
    fn other_commands_always_ask_git() {
        let [first, second, _] = looks(&["barnhouse", "doctor"]);
        assert!(first.is_empty());
        assert_eq!(second, ["b.txt"]);
    }
}
