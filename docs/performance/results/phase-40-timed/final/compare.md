
### s

| metric | before (mean of 2) | after (mean of 2) | change | verdict |
|---|---|---|---|---|
| sizes.10000.after_commit.first_search.p50_ms | 76.7 | 75.65 | -1.05 (-1.4%) | within noise (spread b 0.2, a 2.1) |
| sizes.10000.after_commit.first_search.p95_ms | 77 | 76 | -1 (-1.3%) | within noise (spread b 0.4, a 2.6) |
| sizes.10000.after_commit.second_search.p50_ms | 36.4 | 36.55 | +0.15 (+0.4%) | within noise (spread b 0, a 0.1) |
| sizes.10000.after_commit.second_search.p95_ms | 37.7 | 36.65 | -1.05 (-2.8%) | within noise (spread b 2, a 0.1) |
| sizes.10000.clean.context_compile.p50_ms | 65.45 | 59.5 | -5.95 (-9.1%) | faster/smaller (spread b 0.1, a 0.2) |
| sizes.10000.clean.context_compile.p95_ms | 66.65 | 60.55 | -6.1 (-9.2%) | faster/smaller (spread b 0.3, a 0.1) |
| sizes.10000.clean.search.p50_ms | 33.75 | 33.7 | -0.05 (-0.1%) | within noise (spread b 0.1, a 0.2) |
| sizes.10000.clean.search.p95_ms | 34.4 | 34.3 | -0.1 (-0.3%) | within noise (spread b 0, a 0.4) |
| sizes.10000.cold_index_rss_bytes | 2.694e+07 | 2.707e+07 | +1.393e+05 (+0.5%) | within noise (spread b 2.95e+05, a 8.19e+04) |
| sizes.10000.cold_index_s | 1.125 | 1.295 | +0.17 (+15.1%) | SLOWER/LARGER (spread b 0.03, a 0.03) |
| sizes.10000.database_bytes | 5.727e+07 | 5.851e+07 | +1.239e+06 (+2.2%) | SLOWER/LARGER (spread b 0, a 3.69e+04) |
| sizes.10000.dirty.context_compile.p50_ms | 81.3 | 75.85 | -5.45 (-6.7%) | faster/smaller (spread b 0.2, a 0.1) |
| sizes.10000.dirty.context_compile.p95_ms | 87.25 | 82.15 | -5.1 (-5.8%) | faster/smaller (spread b 0.1, a 0.5) |
| sizes.10000.dirty.search.p50_ms | 48.6 | 49.05 | +0.45 (+0.9%) | within noise (spread b 0.2, a 0.1) |
| sizes.10000.dirty.search.p95_ms | 57 | 56.8 | -0.2 (-0.4%) | within noise (spread b 0.6, a 0) |
| sizes.10000.hooks.after_edit.p50_ms | 49.05 | 45.3 | -3.75 (-7.6%) | faster/smaller (spread b 0.1, a 0.2) |
| sizes.10000.hooks.after_edit.p95_ms | 55.4 | 51.55 | -3.85 (-6.9%) | faster/smaller (spread b 0.6, a 0.3) |
| sizes.10000.hooks.first_after_edit_ms | 60.2 | 58 | -2.2 (-3.7%) | faster/smaller (spread b 0.2, a 1.2) |
| sizes.10000.hooks.pre_edit.p50_ms | 5.95 | 5.9 | -0.05 (-0.8%) | within noise (spread b 0.1, a 0) |
| sizes.10000.hooks.pre_edit.p95_ms | 6.3 | 6.25 | -0.05 (-0.8%) | within noise (spread b 0, a 0.1) |
| sizes.10000.hooks.read.p50_ms | 5.85 | 5.9 | +0.05 (+0.9%) | within noise (spread b 0.1, a 0) |
| sizes.10000.hooks.read.p95_ms | 6.35 | 6.35 | +0 (+0.0%) | within noise (spread b 0.1, a 0.1) |
| sizes.10000.noop_index_s | 0.0715 | 0.07 | -0.0015 (-2.1%) | within noise (spread b 0.001, a 0.002) |
| sizes.10000.rss_bytes.context_compile | 2.162e+07 | 2.01e+07 | -1.516e+06 (-7.0%) | faster/smaller (spread b 2.13e+05, a 1.31e+05) |
| sizes.10000.rss_bytes.noop_index | 2.115e+07 | 2.123e+07 | +8.192e+04 (+0.4%) | within noise (spread b 1.97e+05, a 6.55e+04) |
| sizes.10000.rss_bytes.pre_edit_hook | 1.196e+07 | 1.222e+07 | +2.621e+05 (+2.2%) | SLOWER/LARGER (spread b 9.83e+04, a 6.55e+04) |
| sizes.10000.rss_bytes.read_hook | 1.334e+07 | 1.352e+07 | +1.72e+05 (+1.3%) | within noise (spread b 8.19e+04, a 6.55e+04) |
| sizes.10000.rss_bytes.search | 1.491e+07 | 1.497e+07 | +6.554e+04 (+0.4%) | within noise (spread b 9.83e+04, a 0) |
| sizes.10000.rss_bytes.version | 7.75e+06 | 7.799e+06 | +4.915e+04 (+0.6%) | within noise (spread b 0, a 3.28e+04) |
| sizes.100000.after_commit.first_search.p50_ms | 429.6 | 425.9 | -3.8 (-0.9%) | within noise (spread b 5.5, a 19.5) |
| sizes.100000.after_commit.first_search.p95_ms | 441.5 | 440.4 | -1.1 (-0.2%) | within noise (spread b 17.3, a 30.5) |
| sizes.100000.after_commit.second_search.p50_ms | 160.7 | 161.8 | +1.15 (+0.7%) | within noise (spread b 0.7, a 1.6) |
| sizes.100000.after_commit.second_search.p95_ms | 161.9 | 163.2 | +1.3 (+0.8%) | within noise (spread b 1.6, a 1) |
| sizes.100000.clean.context_compile.p50_ms | 363.2 | 285.9 | -77.35 (-21.3%) | faster/smaller (spread b 2.1, a 2.8) |
| sizes.100000.clean.context_compile.p95_ms | 366.3 | 290 | -76.3 (-20.8%) | faster/smaller (spread b 0.4, a 7.6) |
| sizes.100000.clean.search.p50_ms | 136.5 | 136.9 | +0.45 (+0.3%) | within noise (spread b 0.6, a 1.7) |
| sizes.100000.clean.search.p95_ms | 138 | 138.7 | +0.7 (+0.5%) | within noise (spread b 0.2, a 1.8) |
| sizes.100000.cold_index_rss_bytes | 3.917e+07 | 3.941e+07 | +2.458e+05 (+0.6%) | within noise (spread b 1.47e+05, a 4.92e+04) |
| sizes.100000.cold_index_s | 19.2 | 23.8 | +4.6 (+24.0%) | SLOWER/LARGER (spread b 0.11, a 0.07) |
| sizes.100000.database_bytes | 5.714e+08 | 5.846e+08 | +1.317e+07 (+2.3%) | SLOWER/LARGER (spread b 4.92e+04, a 8.19e+04) |
| sizes.100000.dirty.context_compile.p50_ms | 435.4 | 356.4 | -79 (-18.1%) | faster/smaller (spread b 0.9, a 2.3) |
| sizes.100000.dirty.context_compile.p95_ms | 444.9 | 368.6 | -76.3 (-17.2%) | faster/smaller (spread b 1.9, a 6.5) |
| sizes.100000.dirty.search.p50_ms | 201.4 | 201.7 | +0.3 (+0.1%) | within noise (spread b 0.4, a 1.4) |
| sizes.100000.dirty.search.p95_ms | 213.5 | 218.9 | +5.4 (+2.5%) | within noise (spread b 8.2, a 0.2) |
| sizes.100000.hooks.after_edit.p50_ms | 237.6 | 197.6 | -39.95 (-16.8%) | faster/smaller (spread b 0.9, a 1.4) |
| sizes.100000.hooks.after_edit.p95_ms | 252.4 | 211.3 | -41.1 (-16.3%) | faster/smaller (spread b 2.2, a 1.4) |
| sizes.100000.hooks.first_after_edit_ms | 275.3 | 237.6 | -37.7 (-13.7%) | faster/smaller (spread b 7.4, a 9.2) |
| sizes.100000.hooks.pre_edit.p50_ms | 6.3 | 6.25 | -0.05 (-0.8%) | within noise (spread b 0, a 0.1) |
| sizes.100000.hooks.pre_edit.p95_ms | 6.6 | 6.6 | +0 (+0.0%) | within noise (spread b 0, a 0) |
| sizes.100000.hooks.read.p50_ms | 5.95 | 5.9 | -0.05 (-0.8%) | within noise (spread b 0.1, a 0.2) |
| sizes.100000.hooks.read.p95_ms | 6.45 | 6.45 | +0 (+0.0%) | within noise (spread b 0.3, a 0.3) |
| sizes.100000.noop_index_s | 0.4295 | 0.423 | -0.0065 (-1.5%) | within noise (spread b 0.001, a 0.022) |
| sizes.100000.rss_bytes.context_compile | 3.06e+07 | 3.059e+07 | -8192 (-0.0%) | within noise (spread b 1.64e+04, a 0) |
| sizes.100000.rss_bytes.noop_index | 6.075e+07 | 6.075e+07 | +0 (+0.0%) | within noise (spread b 3.28e+04, a 2.29e+05) |
| sizes.100000.rss_bytes.pre_edit_hook | 1.198e+07 | 1.221e+07 | +2.376e+05 (+2.0%) | within noise (spread b 1.64e+05, a 8.19e+04) |
| sizes.100000.rss_bytes.read_hook | 1.339e+07 | 1.352e+07 | +1.311e+05 (+1.0%) | within noise (spread b 0, a 0) |
| sizes.100000.rss_bytes.search | 3.062e+07 | 3.061e+07 | -8192 (-0.0%) | within noise (spread b 0, a 1.64e+04) |
| sizes.100000.rss_bytes.version | 7.758e+06 | 7.832e+06 | +7.373e+04 (+1.0%) | within noise (spread b 4.92e+04, a 0) |
