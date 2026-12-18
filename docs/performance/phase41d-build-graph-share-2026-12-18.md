# Phase 41d step 1: how much of the Python and Go after-edit hook is `build_graph`? (2026-12-18)

**Decision rule, written before any measurement.** For Python edits on Django (`56b3b1bf`, `.py`) and Go edits on Terraform (`ff79b3b4`, `.go`),
take the p50 of the after-edit hook's whole-process time (the `scale-benchmark.py --repo ... --edit-ext` workload) and the p50 of the time spent
inside `NativeBackend::build_graph` during those same hooks (paired per hook, summed if called more than once). If the ratio
`build_graph p50 / hook p50` is **under 0.5 on either repository, 41d is dropped** (the brief's premise, that building the whole graph is the
main cost, is wrong). Only if it is 0.5 or more on both is a narrowing design worth writing. As a secondary number, the whole graph load
(`graph_reading`: `current_files` + `current_imports` + `build_graph`) is reported too, but the rule uses `build_graph` alone because that is what
the brief names; if the two sides of the rule disagree, the report says so and the user decides.

Results follow below once measured.
