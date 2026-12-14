//! The "when to use Barnhouse" block that `barnhouse setup --instructions`
//! writes into an agent's rules file (`CLAUDE.md`, `AGENTS.md`, `GEMINI.md`,
//! `.cursor/rules/barnhouse.mdc`). It states the same triggers as
//! [`INSTRUCTIONS`](crate::INSTRUCTIONS); a test keeps the tool names aligned.

/// Block text (Markdown, without the marker comments setup adds).
pub const AGENT_RULES: &str = "## Barnhouse\n\
Barnhouse indexes the Git repositories of this workspace and keeps engineering memory that humans approved. \
Its index of symbols, imports and calls spans every registered repository, which text search does not.\n\
- Who calls or imports X, or what changes if X changes: `barnhouse_trace` (skips comments and strings; \
follows links across repositories).\n\
- Before editing a file: `barnhouse_file_context` lists the approved decisions and constraints citing it \
and what depends on it.\n\
- A new task or an unfamiliar area: `barnhouse_context_compile` returns ranked code, related files and \
memories within a token budget.\n\
- Where a symbol or path is defined: `barnhouse_search`.\n\
- Progress is recorded with `barnhouse_task_checkpoint`; what was learned is proposed with \
`barnhouse_memory_propose`, and only a human can approve it.\n";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::INSTRUCTIONS;
    use std::collections::BTreeSet;

    fn tool_names(text: &str) -> BTreeSet<String> {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|w| w.starts_with("barnhouse_"))
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn rules_name_the_tools_the_server_instructions_name() {
        assert_eq!(tool_names(AGENT_RULES), tool_names(INSTRUCTIONS));
    }

    #[test]
    fn rules_are_short_and_name_only_real_tools() {
        // Markers add about 150 characters; the budget is ~900 for the text.
        assert!(AGENT_RULES.len() < 1_000, "{}", AGENT_RULES.len());
        let real: BTreeSet<String> = crate::TOOLS.iter().map(|t| t.name.to_owned()).collect();
        for name in tool_names(AGENT_RULES) {
            assert!(real.contains(&name), "{name} is not an MCP tool");
        }
    }
}
