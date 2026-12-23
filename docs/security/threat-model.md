# Threat model and security tests

Spec §10 lists the security requirements. Status per requirement:

| # | Requirement | Status |
|---|---|---|
| 1 | Canonicalize paths; defend against traversal and symlink escapes | **M1–M2**: workspace and repository roots canonicalized; state dirs must resolve inside root; storage paths relative without `..`; `PathScope` rejects traversal, absolute, NUL and symlink escapes (used by indexing from M3). |
| 2 | Scope operations to registered repositories | **Implemented**: registrations are explicit, canonical and non-overlapping; backups are refused inside repositories; the MCP server serves one workspace fixed at start and cannot register repositories |
| 3 | Read-only mode | **Partial (M1)**: read-only store mode used by `doctor`; `index.freshness` reads the index and the refresh queue through a read-only connection and takes no index lock |
| 4 | Command allowlists | **Out of scope**: Barnhouse never executes commands for agents (see TARGET_ARCHITECTURE.md) |
| 5 | Approval for destructive ops | **Implemented for Barnhouse-owned data**: `db restore` requires `--yes` and keeps a pre-restore copy; memory approvals arrive with the memory engine. Merges are out of scope |
| 6 | Isolated worktrees | **Out of scope**: owned by external agents |
| 7 | Preserve user modifications | **M1**: `init` never overwrites config; existing dirs untouched |
| 8 | Exclude secrets; redact logs | **M3**: no source content logged; remote URL credentials redacted; secret-like files (`.env*` except templates, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `*.jks`, `*.keystore`, `*.tfstate`, `*.tfvars`, `id_rsa`-style keys, `.npmrc`, `.pypirc`, `.netrc`, `.git-credentials`, `credentials(.json)`, `secrets.*`) are never read, hashed or stored |
| 9 | Validate every MCP request | **Phase 6**: see below |
| 10 | No network listeners by default | **M1**: none exist; the MCP server (Phase 6) is stdio only |
| 11 | No shell string execution | **M2**: `git` is executed with an argument vector, no shell, no stdin, a timeout, `GIT_TERMINAL_PROMPT=0`, `GIT_OPTIONAL_LOCKS=0`, and `core.fsmonitor=false` (a repository's config cannot run programs through Barnhouse). **Phase 29a**: inherited variables that redirect Git are removed and `GIT_NO_LAZY_FETCH=1` is set (see below). **Phase 5**: the only other program is the user-configured codebase-memory-mcp executable, configured in the workspace's `config.toml`; see ADR 0073 and ADR 0075 for configs the user did not write: a process started without `--workspace` runs a discovered config's program only if the workspace is owned by the user and trusted (see below). **42Q4**: all three programs run through `barnhouse_shared::process::run_bounded`, which drains both pipes and bounds the wait after a kill to 5 s. Git output is read in full (no cap); `gh` output is capped at 16 MiB and codebase-memory at 8 MiB. A grandchild process that keeps a pipe open can still delay the reader after a normal exit (open follow-up) |
| 12c | Agent skill file (`setup --skill`, 42C2) | Writes `.claude/skills/barnhouse/SKILL.md` (project) or `~/.claude/skills/barnhouse/SKILL.md` (user), through the same plan, confirmation, backup and `write_atomic` path as other setup files. **Ownership marker:** the file carries a blake3 hash of its text; setup overwrites or deletes only an unedited file of its own, never an edited or foreign `SKILL.md` without `--force` (`skill_refuses_an_edited_or_foreign_file_until_force`, `skill_remove_keeps_an_edited_file_unless_forced_and_plain_remove_is_quiet`); `--force` is honoured only with an explicit `--skill`. **Bounded reads:** setup and `doctor` read the file with the 4 MiB regular-file reader, so a FIFO, a device or a huge file is skipped or refused, never read to the end (`doctor_reads_a_skill_with_a_bound_and_skips_non_regular_files`); a non-UTF-8 file is refused with a hint (`doctor_says_edited_skills_need_force_and_a_non_utf8_skill_says_to_move_it`). **Refused characters:** control and bidirectional characters (`skill_refuses_control_characters_in_the_pinned_paths`) and a backtick in the program or workspace path, which would close the inline-code span (`skill_refuses_a_backtick_in_the_pinned_paths_and_keeps_odd_paths_in_one_span`); paths are shell-quoted. **Pinned user scope:** every CLI line carries `--workspace <root>` (ADR 0073), so nothing in the skill finds a workspace from the working directory (`user_scope_skill_goes_to_home_and_stays_pinned_to_the_workspace`). Workspace-scope targets cannot leave the workspace through a symlinked directory (`skill_refuses_a_symlinked_directory_that_leaves_the_workspace`). **Not covered:** a `SKILL.md` that is itself a symlink is written and removed at its target, as for other home-directory files; the CLI lines use POSIX single quotes, which Windows `cmd` does not understand. The skill text tells agents never to approve memories; that is advice, not a control |
| 12b | Agent settings | **Phase 18**: written only by `barnhouse setup`, after printing the diff and a confirmation (`--yes` for scripts; refused without a terminal), with backups in `.barnhouse/backups/setup/`; only Barnhouse's own entries change; unparseable files and workspace paths escaping through symlinks are refused; `~/.claude.json` is never edited |
| 12a | Network use | **Phase 16**: only `memory capture reviews`, on explicit request, through the user's `gh` (`gh api` GET, argument vector, no shell, prompts disabled, 60 s timeout, 16 MiB cap); reviewer identities are not stored; comment text is credential-screened before it is proposed |
| 12 | No source upload via sync | **Not applicable yet**: no sync exists; nothing is uploaded |

## Pruning automatic backups (`db maintain --prune-backups`, 42U3)

| Threat | Mitigation | Tests |
|---|---|---|
| Deleting a file Barnhouse did not write | Only exact name shapes in the known directories (`pre-migration-v<n>-to-v<n>-<stamp>.db`, `pre-restore-<stamp>.db`, run directories named by a timestamp); `db backup` files, strays and misshapen names are never counted, sized or deleted; a user file saved under exactly such a name in those directories would be pruned | `run_directory_stamps_have_an_exact_shape`, `a_stray_directory_does_not_displace_a_real_backup`, `misshapen_database_backup_names_are_never_listed`, `manual_backups_and_foreign_files_are_untouched` |
| Following a symbolic link out of the backup directories | Entries and `backups/`, `backups/setup`, `backups/config` are checked with `symlink_metadata`; links are skipped, a linked directory is an error before anything is deleted, and each parent is re-checked just before a delete. **Not covered:** ancestors (`.barnhouse`, `.barnhouse/state`, the database's parent) are not checked for links and check-then-delete is not atomic, so this assumes no hostile local writer to `.barnhouse/` | `symlinks_are_skipped_not_followed`, `a_symlinked_backup_directory_is_refused` |
| Hiding backups behind an unreadable directory | Unreadable directories are listed by `doctor` (warning) and make `prune` fail before deleting anything | `an_unreadable_directory_is_reported_and_blocks_pruning` |
| Losing the last good backup | The newest of each kind always stays (`=0` acts as `=1`); `--dry-run` lists first; no deletion without the explicit flag | `prune_never_removes_the_newest_even_with_zero`, `dry_run_lists_and_deletes_nothing` |
| A failure hiding what was deleted | Failures are collected, the rest goes on, the report is printed, then the exit code is non-zero | `a_failed_deletion_is_reported_and_the_rest_goes_on`, `a_failed_backup_deletion_is_printed_and_exits_nonzero` |
| Control characters in `doctor` text | Details are flattened with `one_line` when printed | `doctor_details_are_printed_on_one_line` |

## External backend: codebase-memory-mcp (Phase 5)

| Threat | Mitigation | Tests |
|---|---|---|
| Running an unintended program | Only `knowledge.codebase_memory.command`: an absolute path or a bare name on `PATH` (absolute `PATH` entries only); relative paths rejected by config validation and resolution; never bundled or downloaded; configured in the workspace's `config.toml`; see ADR 0073 for configs the user did not write. A `.barnhouse/config.toml` the user did not write (cloned repository, planted `/tmp/.barnhouse`) can name this program. Closed for processes started without `--workspace` (ADR 0075): only trusted, owned workspaces are used. A trusted workspace's config is the user's responsibility; a workspace given with `--workspace` or `BARNHOUSE_WORKSPACE` is the user's choice and is not checked | `programs_resolve_from_absolute_paths_or_path_only`, config tests, `an_unpinned_server_in_an_untrusted_b_never_runs_its_backend`, `an_unpinned_hook_in_an_untrusted_b_never_runs_its_backend` |
| Mutating repositories or external state | Read-only allowlist (`list_projects`, `index_status`, `search_graph`, `trace_path`) checked before spawning; `persistence` refused | `only_read_only_tools_can_be_called`; end-to-end tool log check |
| Argument injection | No shell; arguments travel as JSON in a 0600 temporary file removed after the call | `arguments_travel_in_a_file_and_the_envelope_is_returned` |
| Hangs and resource exhaustion | Per-call timeout and cancellation kill the process; stdout capped at 8 MiB, stderr at 64 KiB | `slow_processes_time_out_and_cancellation_stops_them` |
| Leaking credentials via error text | stderr and tool errors cut to one line, 300 chars; withheld if credential-shaped | `failures_report_a_bounded_screened_message` |
| Reading outside a repository | Snippet text read through `PathScope` (traversal and symlink escapes refused) | `snippets_are_read_from_the_working_tree` |
| Malformed or drifted output | Payloads validated by column name; mismatches are `contract` errors; versions < 0.12.1 refused | envelope and version tests |

## MCP server (Phase 6)

| Threat | Mitigation | Tests |
|---|---|---|
| Agents approving their own memories | No approval tool; callers are always `ActorKind::Agent`; the memory service refuses non-human decisions; arguments such as `approve` are rejected as unknown fields | `agents_propose_and_cannot_self_approve`, `an_agent_session_over_stdio` |
| Malicious arguments | Unknown fields rejected; generated schemas; targets with absolute, backslash or `..` paths refused by the shared parser; snippet reads through `PathScope`; repository ids validated by the services | `tool_call_errors`, `parses_targets`, `an_agent_session_over_stdio` |
| Command injection | No tool runs a program named by request input; Git runs with fixed argument vectors and codebase-memory-mcp only as configured by the user | `an_agent_session_over_stdio` (shell metacharacters in queries) |
| Modifying repositories or configuration | No tool writes outside the Barnhouse database; registration, indexing, restore and configuration are not exposed | `an_agent_session_over_stdio` (repository and `config.toml` unchanged), `tool_catalogue_is_well_formed_and_excludes_human_operations` |
| Resource exhaustion | Messages over 1 MiB refused; results over 512 KiB refused; page sizes, depths and token budgets bounded by the services; bounded input queue; cancellation | `bounded_line_reads`, `oversized_results_are_refused_not_cut`, `stdio_loop_answers_in_order_and_honours_cancellation` |
| Corrupting the protocol stream | stdout carries only protocol messages (also with `--json`); logs on stderr record tool names and timings, never arguments or results | `refuses_to_start_outside_a_workspace` |
| Spoofed agent names | Names are labels for attribution, sanitized to `[a-z0-9._-]{1,64}`; they grant nothing | `agent_identity` |

## Content terms index (Phase 11)

| Threat | Mitigation | Tests |
|---|---|---|
| Storing source code | Contentless FTS5: terms and positions only, never text; snippets are still read from disk | `content_search_ranks_files_by_their_terms` |
| Indexing secrets | Only identifiers and comments (never string literals); long digit-heavy tokens dropped; secret files are never read | `search_terms_come_from_identifiers_and_comments_only`, `random_looking_tokens_are_dropped`, `text_search_ranks_files_by_content_terms` |
| Unbounded index growth | 20,000 terms per file; rows deleted with their file version | — |

## Commit history (Phase 29a, ADR 0035; removed in 0.2.0, ADR 0063)

Barnhouse no longer reads commit history: `git log` is not run and the tables
of migration 0015 are neither written nor read (a database that already
holds history keeps its rows until a future migration drops them). The table
below records what the feature guarded against, for databases and
checkouts of the 0.1.x era. It was read only when `[context] similar_commits`
was on (default off), locally, with one `git log` per HEAD change per
repository. The tests named below were deleted with it.

| Threat | Mitigation | Tests |
|---|---|---|
| Inherited environment redirecting Git (another repository, config, object store, diff or pager program, SSH or askpass command) | Every Git call removes `GIT_DIR`, `GIT_WORK_TREE`, `GIT_CONFIG`, `GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT`, `GIT_OBJECT_DIRECTORY`, `GIT_ALTERNATE_OBJECT_DIRECTORIES`, `GIT_INDEX_FILE`, `GIT_COMMON_DIR`, `GIT_NAMESPACE`, `GIT_EXTERNAL_DIFF`, `GIT_DIFF_OPTS`, `GIT_PAGER`, `GIT_EDITOR`, `GIT_ASKPASS`, `GIT_SSH`, `GIT_SSH_COMMAND`, `GIT_PROXY_COMMAND` and similar; `HOME`, `PATH` and the user's global-config choices stay | `inherited_git_environment_does_not_redirect_calls` |
| Network access from a partial clone | `GIT_NO_LAZY_FETCH=1` on every call. Git 2.45 and later honour it: missing objects are an error, not fetched. Older Git ignores the variable and may still fetch missing objects in a partial clone | `partial_clones_never_fetch_missing_objects` (expects Git 2.45+) |
| Input read as Git options | Fixed argument vectors; the revision must be a full commit id and follows `--end-of-options`; paths follow `--` | `option_like_revisions_are_refused_without_side_effects`, `option_like_paths_are_not_options`, `rejects_revisions_that_are_not_full_commit_ids` |
| Repository config running programs during `git log` | Signatures (`log.showSignature=false`, `--no-show-signature`), notes, external diff and textconv off; no merges; output forced to UTF-8 | `signature_verification_program_never_runs`, `log_output_is_utf8_whatever_the_repository_configures` |
| Storing secrets or personal data from messages | Raw bodies are never stored, only up to 256 search terms; a body with a detected secret keeps no terms; subjects are screened (`[withheld]`, no terms, when credential-shaped) and cut to 72 characters; trailer lines naming a person by email (`Signed-off-by:`, `Co-authored-by:` …) are removed before tokenizing; secret-like file names are dropped from changed paths | `stored_commits_keep_screened_subjects_and_terms_only`, `identity_trailers_are_not_history_terms`, `drops_invalid_and_secret_paths` |
| Newer or foreign history leaking into results | History is read at the snapshot's commit and counts only while its recorded commit equals the current snapshot's, and only for current files of registered repositories; unregistered repositories return nothing | `history_is_read_at_the_snapshot_commit_when_head_moved_after_it`, `history_read_at_another_head_never_counts`, `unregistered_repositories_return_nothing_and_maintenance_releases_them` |
| Unbounded cost | At most 2,000 commits per read; commits touching more than 100 paths keep no paths; reads skipped when the time budget is short; a failed read never fails indexing | `large_commits_keep_message_but_no_paths`, `cancelled_or_out_of_budget_history_reads_keep_the_old_history` |

## Agent activity timeline (Phase 9)

| Threat | Mitigation | Tests |
|---|---|---|
| Recording secrets, prompts or code | Hooks send paths and tool names only: no file contents, search patterns or command text (no fields for them); MCP entries keep one bounded input line, `[withheld]` when credential-shaped | `reads_searches_and_commands_carry_no_content`, `activity_combines_hooks_and_mcp_calls` (output scanned for the password and file content), `summaries_are_bounded_and_screened` |
| Recording places outside the workspace | Paths and search directories outside registered repositories are dropped | `ingest_builds_an_activity_timeline` |
| Unbounded growth | Entries older than 14 days and beyond 50,000 per workspace are deleted on every write (configurable: `[activity] retention_days` 1–365, `max_entries` 1,000–1,000,000) | `activity_is_listed_newest_first_and_pruned`, `old_activity_is_pruned_on_write` |
| Breaking agent calls | Recording happens after the MCP call and failures are only logged; hooks still fail open | `tool_calls_are_recorded_on_the_activity_timeline`, `hooks_fail_open` |

## Terminal interfaces and workspace map (Phase 8)

| Threat | Mitigation | Tests |
|---|---|---|
| Approving a memory by accident | The dashboard asks for an explicit `y` after `a`; rejecting needs a reason; both go through the memory service and are audited as the local human | `dashboard_views_and_actions` |
| Reading outside a repository for the map | `package.json` files come from the current snapshot (outside `node_modules`), are read through `PathScope`, at most 200 per repository and 256 KiB each | `maps_package_and_http_links_between_repositories` |
| Overstating relationships | Every link is `inferred` with a confidence and file-and-line evidence on both sides | `links_packages_and_http_calls_across_repositories` |
| Leaking typed input | The shell keeps history in memory only; nothing is written to disk | — |

## Sessions, tasks and hooks (Phase 7)

| Threat | Mitigation | Tests |
|---|---|---|
| Storing prompts, transcripts or file contents | The hook adapter deserializes only ids, event name, cwd, source/reason, tool name and file path; events have no field for content; unknown event fields are rejected | `file_tools_report_paths_only`, `claude_code_hooks_carry_work_across_compaction` (database scanned for prompt text and transcript path) |
| Recording paths outside repositories | Paths are canonicalized and mapped to registered repositories; `.git`, `..` and outside paths are ignored | `sessions_attribute_file_changes_to_the_focused_task` |
| Disrupting the agent | `hooks claude-code run` always exits 0, never blocks, writes to stdout only Claude Code hook output (session-start, prompt and edit context, the session-end nudge, PreCompact notes); hook context bounded below Claude Code's 10,000-character cap | `hooks_fail_open`, `stays_within_the_limit` |
| Steering the compaction summary (`PreCompact`, Phase 25b) | Claude Code turns the hook's stdout into instructions for the compaction summary. Barnhouse prints only references by id (task, memories, packets, edited files), each with the tool that fetches it again; at most 10 memories, 5 packets and 20 files. Task titles, memory titles and file paths are stripped of control characters, so stored text cannot add lines of its own. The hook reads only and fails open | `compaction_notes_name_what_the_session_was_given`, `compaction_notes_keep_titles_and_paths_on_one_line`, `hook_values_are_made_single_line_and_normal_ones_kept`, `pre_compact_names_what_to_keep`, `hooks_fail_open` |
| Modifying agent configuration | Settings are printed, never written | `generic_events_and_settings` |
| Credentials in checkpoints or tasks | Titles, descriptions, outcomes, summaries and next steps are length-bounded and rejected when credential-shaped | `task_input_is_validated`, `text_checks` |
| Hook commands run with the user's permissions | Exec-form settings (no shell); Barnhouse runs no commands from hook input | `outputs` |

## Memory safety

- Credential-like text (keys, tokens, JWTs, credential assignments, URLs with
  credentials) is rejected in titles, content, notes and URLs.
- Content is limited to 8,000 characters: memories hold distilled knowledge, never transcripts.
- Versions cannot be edited or deleted (database triggers); approval is human-only
  and conflicts are explicit. Audit events carry identifiers, not content.
- The CLI acts as the local human user. Agents should use MCP, where every
  call is attributed to an agent and approval is refused (Phase 6). Nothing
  stops an agent from running the CLI itself; that is the host's permission
  model to enforce.

## Indexing safety (M3)

- Discovery never follows symlinks and never descends into nested Git repositories.
- Files are read only inside the canonical repository root returned by Git.
- Extractor panics are contained per file; the file is recorded as `failed`.
- Index runs are serialized per repository with an advisory lock.

Tests: `excludes_secret_files_without_reading_them`, `never_follows_symlinks`,
`skips_nested_repositories`, `secret_name_rules` (discovery).

## Security tests in M2

- `barnhouse-workspace::scope`: traversal, absolute, NUL, symlink escape, internal symlinks
- `barnhouse-repositories`: `repository_fsmonitor_config_is_not_executed`, `inspection_does_not_modify_the_repository`
- `barnhouse-shared::redact`: credential stripping
- CLI: `remote_credentials_are_never_printed` (stdout, stderr and database file), `repo_remove_preserves_files`
- Application: overlap/nesting rejection, workspace-containment rejection, user changes preserved

## Security tests in M1

- `barnhouse-workspace`: `refuses_symlinked_state_dir_escaping_root`, `config_is_never_overwritten`; the trust record and owner check (42C8, see below)
- `barnhouse-config`: rejects absolute / `..` storage paths
- `barnhouse-shared`: slug IDs reject `/`, `..`, control characters
- CLI: `reinit_exits_5_and_preserves_config`, `doctor_detects_missing_database_without_recreating_it`

## Workspace trust (42C8, ADR 0075)

Without `--workspace`, a command, hook or MCP server finds its workspace by walking up from a directory, and a directory can hold a
`.barnhouse/config.toml` the user did not write. The config names a program (`knowledge.codebase_memory.command`) and the repositories
that are indexed and served, so a discovered workspace is used only if it is **owned** by the user (Unix) and **trusted** in a per-user
record outside every workspace (`$BARNHOUSE_CONFIG_DIR`, else `$XDG_CONFIG_HOME/barnhouse` or `~/.config/barnhouse` on Unix, `%APPDATA%\barnhouse`
on Windows; file `trusted-workspaces.toml`). A pinned workspace skips both checks.

| Threat | Mitigation | Tests |
|---|---|---|
| A planted `/tmp/.barnhouse` or a parent directory's workspace found from the working directory | Owner check (`.barnhouse` and `config.toml` owned by the effective uid, not writable by others, never a symbolic link) **and** a trust record entry for the canonical root. Both fail closed: a typed command exits 16 (`untrusted_workspace`) with a hint, a hook exits 0 silently, `mcp serve` answers every call with `untrusted_workspace`. Nothing of the candidate is read first: no `config::load`, no database open or migration, no program | `a_typed_command_in_an_owned_but_untrusted_workspace_is_refused_unless_pinned`, `discover_trusted_needs_the_root_to_be_listed`, `a_workspace_owned_by_someone_else_or_with_links_is_refused_even_when_listed` |
| A cloned repository that ships `.barnhouse/config.toml` (and a database) | The same: it is not in the record, and `init` trusts only what it created. Discovery never falls back to an outer workspace when the inner one is not trusted | `an_unpinned_server_in_an_untrusted_b_never_runs_its_backend`, `an_unpinned_hook_in_an_untrusted_b_never_runs_its_backend`, `an_untrusted_workspace_does_not_fall_back_to_an_outer_trusted_one`, `an_untrusted_inner_workspace_never_falls_back_to_a_trusted_outer_one` |
| A shipped database with a current snapshot for a repository outside the workspace, re-indexed by a hook or an MCP query | The untrusted workspace's database is never opened, so nothing is re-walked and no identifier reaches a reply. The trusted control shows the path is reachable | `an_untrusted_workspace_never_moves_the_index_of_a_repository_outside_it`, `a_trusted_workspace_does_reach_the_outside_repository`, `an_untrusted_workspace_never_indexes_a_repository_that_was_never_indexed` |
| A symlinked `.barnhouse` or `config.toml` | The owner check uses `symlink_metadata` and refuses links; it does not climb to a parent | `a_symbolic_link_is_refused_never_followed` |
| A tampered or planted trust file | Read through one open handle: a regular file of at most 1 MiB, owned by the effective uid, not writable by group or others; its directory likewise. Any failure gives an empty list and a reported problem (fail closed). Opened non-blocking, so a FIFO is a problem, not a hang. Written under a lock, re-read under it, replaced atomically, created 0600 in a 0700 directory; a file with a problem (or a newer version) is never overwritten | `a_group_or_world_writable_file_is_a_problem`, `a_writable_directory_is_a_problem`, `a_fifo_at_the_file_path_is_a_problem_and_does_not_block`, `a_newer_version_is_a_problem_and_is_never_overwritten`, `files_and_directory_are_created_private_even_under_umask_002` |
| An agent granting trust | Only `workspace trust`, `workspace untrust` and `init` write the record. Hooks, `setup` and MCP never do, no MCP tool or prompt exposes it, and the `untrusted_workspace` text tells the agent not to run the command. **Open:** an agent with a shell can run `barnhouse workspace trust --yes` itself; that is the host's permission model, like any other program it can run | `an_unpinned_server_in_an_untrusted_b_never_runs_its_backend` (text), `eight_processes_trusting_at_once_all_land_and_leave_no_temporary_files` |
| Terminal escapes from paths, repository paths, the configured command or the trust-file problem | Every such text goes through `one_line` and a 300-character cap in the review, errors, MCP text, `workspace trusted`, `doctor` and the first-run guide | `a_directory_name_with_escape_and_newline_is_printed_on_one_line`, `the_first_run_guide_names_a_workspace_that_is_not_trusted`, `a_path_with_control_characters_round_trips_and_problems_are_one_line` |
| `BARNHOUSE_CONFIG_DIR` pointing somewhere relative | Must be absolute; a relative value is an error and trusts nothing, never resolved against the working directory | `a_relative_config_dir_is_an_error_not_resolved_against_the_working_directory` |
| A resumed `init` (a half-initialized directory, possibly with a planted database that names another root) | Trust is recorded for the directory `init` acted on (`open_existing` of its path), never for a root read from the database; the resume is reported with how to undo it. The database itself is used as found, trusted or pinned | `a_resumed_init_trusts_the_directory_not_the_database_root` |
| Invisible or direction-changing characters in a path (right-to-left override and similar) | `untrusted_line` writes U+200B–U+200F, U+202A–U+202E, U+2060–U+2064, U+2066–U+2069, U+FEFF and U+E0000–U+E007F as `\u{XXXX}` in the review, errors, MCP text, `workspace trusted`, `doctor` and the first-run guide. Hook and packet text still use `one_line` only (deferred: it changes delivery fingerprints) | `visible_writes_out_invisible_and_direction_changing_characters`, `a_right_to_left_override_in_a_directory_name_is_written_out_in_the_review_and_the_mcp_text` |
| An agent being pointed at a command that cannot help or must not be run | The MCP text for a workspace that is not owned names the user's fix and says not to change ownership or permissions; the CLI hint for it does not name `workspace trust` (which refuses it); the hint for an untrusted workspace says an agent must ask the user first | `a_workspace_owned_by_someone_else_or_with_links_is_refused_even_when_listed`, `the_hint_for_a_workspace_that_is_not_owned_does_not_point_at_trust` |
| A trust directory others can write to | Refused before the lock file is created in it, with "run `chmod go-w` on it" | `a_fresh_writable_directory_is_refused_before_the_lock_file_is_made` |
| **Not covered** | **Planted database contents:** a workspace's database is used as found, trusted or pinned; trust vouches for `config.toml` only (a `doctor` comparison of `workspaces.root_path` with the root is a candidate follow-up). **Group and gid:** no gid check (it would change the owner rule and defends nothing on macOS, where every user's primary group is `staff`). **Hook and packet text** is not passed through `visible`. **Windows:** no owner check (Unix only); the record is enforced as on Unix and `%APPDATA%` is assumed private by its default ACL. **Path-only trust:** a trusted checkout whose tracked config changes on `git pull` stays trusted. **Check then use:** the owner check runs once, at resolution; a group member with write access to `.barnhouse/`, or anyone with write access to the root directory, is not covered. **Case-insensitive file systems:** a root whose canonical case differs reads as untrusted (the safe direction, untested). Under `sudo` the effective uid is 0 and user-owned workspaces are refused (pass `--workspace`) | — |

## Config schema file and `config validate` (42U5)

| Threat | Mitigation | Tests |
|---|---|---|
| `config validate FILE` reading a FIFO, device or huge file | Regular files only (checked before and after opening, so a FIFO is never opened for reading), at most 1 MiB, else exit 8; `config::load` is unchanged for other callers. A file swapped for a FIFO between the check and the open is not covered | `validate_refuses_a_fifo_without_blocking`, `validate_refuses_a_file_over_1_mib`, `validate_of_a_missing_file_exits_with_the_io_code` |
| Terminal escapes from a hostile config reaching the terminal through `validate` | Diagnostics, warnings, TOML syntax errors (which quote source lines) and the path pass through `one_line` and a 400-character cap before printing. **Open:** the generic error renderer of other commands does not flatten error text, so a hostile `config.toml` can still reach the terminal elsewhere | `validate_output_never_carries_an_escape_byte` |
| The schema writer writing outside the workspace or through a symlink | The state directory must resolve inside the root; the file is replaced atomically; a symlink at `config.schema.json` is removed and replaced, never followed, and the new file does not take the link target's mode. `config.toml` is never touched by `schema --install` | `schema_install_replaces_a_symlink_instead_of_following_it`, `schema_install_writes_the_file_and_never_touches_config_toml`, `schema_file_replaces_a_symlink_and_does_not_take_the_targets_mode` |
