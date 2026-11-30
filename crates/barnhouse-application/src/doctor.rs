//! `barnhouse doctor`: composes read-only checks from every service.

use barnhouse_workspace::WorkspaceLayout;

use crate::repository::RepositoryService;
use crate::workspace::{ValidationReport, WorkspaceService};

/// Run all health checks. Never modifies the workspace or repositories.
pub fn doctor(
    workspace: &impl WorkspaceService,
    repositories: &impl RepositoryService,
    layout: &WorkspaceLayout,
) -> ValidationReport {
    let mut report = workspace.validate(layout);
    if report.config_ok() {
        for check in repositories.checks(layout) {
            report.add(check);
        }
        if let Ok(cfg) = workspace.config(layout)
            && let Some(check) = crate::backends::codebase_memory_check(&cfg, layout)
        {
            report.add(check);
        }
    }
    report
}
