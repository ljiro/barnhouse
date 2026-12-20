# 42P1 — instrumentation patch and how to time it

`hook-breakdown.patch` (against `6e0da97`) adds `barnhouse_shared::prof::span` (active only with `BH_PROF`) and spans for: config loads
(`config.load <fn>`), database opens (`db.open <site>`), every Git process (`git <first three args>`), `refresh`, `graph.read_files_imports`,
`build_graph`, `call_index.read_symbols` / `read_calls` / `build_calls`, `narrow.read_calls_named`, `impact.narrow`, `impact.call_trace`,
`impact.traverse`, `impact.total`, `render.*`. Output format: `PROF\t<depth>\t<label>\t<ms>` on stderr, as `scale-benchmark.py --profile` reads.
Apply with `git apply`; never merge.

Builds (release, `cargo build --release -p barnhouse-cli`, base `6e0da97`; the plain binary is the same commit without the patch):
- instrumented: `$SCRATCH/bin/barnhouse-42P1-instrumented`, sha256 `f2cc8b03b1c37026bc51ae134dc8a2ca272b79df4164dca9310272174c86a92e`
- plain: `$SCRATCH/bin/barnhouse-42P1-main`, sha256 `7fa39dc8324488e7a614ebf4bfe86d6d5cb4e94b6d89970954805c9fa90824c6`

Timing (clerk, exclusive timing lane): see the brief, `docs/tasks/phase-42/42P1-hook-breakdown.md`, step 2.
