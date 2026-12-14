
### synthetic

| metric | before (mean of 2) | after (mean of 2) | change | verdict |
|---|---|---|---|---|
| sizes.10000.after_commit.first_search.p50_ms | 77.15 | 79.25 | +2.1 (+2.7%) | SLOWER/LARGER (spread b 1.5, a 0.3) |
| sizes.10000.after_commit.first_search.p95_ms | 77.9 | 80.1 | +2.2 (+2.8%) | SLOWER/LARGER (spread b 1.6, a 0.2) |
| sizes.10000.after_commit.second_search.p50_ms | 36.6 | 36.3 | -0.3 (-0.8%) | within noise (spread b 0, a 0.2) |
| sizes.10000.after_commit.second_search.p95_ms | 37.1 | 36.55 | -0.55 (-1.5%) | within noise (spread b 0.2, a 0.3) |
| sizes.10000.clean.context_compile.p50_ms | 65.15 | 58.95 | -6.2 (-9.5%) | faster/smaller (spread b 0.3, a 0.1) |
| sizes.10000.clean.context_compile.p95_ms | 66.2 | 59.9 | -6.3 (-9.5%) | faster/smaller (spread b 0, a 0.2) |
| sizes.10000.clean.search.p50_ms | 33.9 | 33.55 | -0.35 (-1.0%) | within noise (spread b 0, a 0.3) |
| sizes.10000.clean.search.p95_ms | 34.85 | 34.4 | -0.45 (-1.3%) | within noise (spread b 0.9, a 0.8) |
| sizes.10000.cold_index_rss_bytes | 2.694e+07 | 2.68e+07 | -1.393e+05 (-0.5%) | within noise (spread b 2.46e+05, a 1.97e+05) |
| sizes.10000.cold_index_s | 1.145 | 1.255 | +0.11 (+9.6%) | SLOWER/LARGER (spread b 0.03, a 0.03) |
| sizes.10000.database_bytes | 5.726e+07 | 5.547e+07 | -1.794e+06 (-3.1%) | faster/smaller (spread b 2.87e+04, a 6.14e+04) |
| sizes.10000.dirty.context_compile.p50_ms | 80.85 | 78.45 | -2.4 (-3.0%) | faster/smaller (spread b 0.5, a 0.1) |
| sizes.10000.dirty.context_compile.p95_ms | 86.9 | 84.15 | -2.75 (-3.2%) | faster/smaller (spread b 0.6, a 0.7) |
| sizes.10000.dirty.search.p50_ms | 48.8 | 51.65 | +2.85 (+5.8%) | SLOWER/LARGER (spread b 0.2, a 0.1) |
| sizes.10000.dirty.search.p95_ms | 56.45 | 57.85 | +1.4 (+2.5%) | SLOWER/LARGER (spread b 1.1, a 0.5) |
| sizes.10000.hooks.after_edit.p50_ms | 48.75 | 47.45 | -1.3 (-2.7%) | faster/smaller (spread b 0.5, a 0.1) |
| sizes.10000.hooks.after_edit.p95_ms | 56 | 54.75 | -1.25 (-2.2%) | within noise (spread b 2.2, a 1.5) |
| sizes.10000.hooks.first_after_edit_ms | 60 | 59.55 | -0.45 (-0.8%) | within noise (spread b 1, a 1.5) |
| sizes.10000.hooks.pre_edit.p50_ms | 5.95 | 5.8 | -0.15 (-2.5%) | faster/smaller (spread b 0.1, a 0) |
| sizes.10000.hooks.pre_edit.p95_ms | 6.3 | 6.1 | -0.2 (-3.2%) | within noise (spread b 0, a 0.2) |
| sizes.10000.hooks.read.p50_ms | 5.85 | 5.8 | -0.05 (-0.9%) | within noise (spread b 0.1, a 0) |
| sizes.10000.hooks.read.p95_ms | 6.25 | 6.15 | -0.1 (-1.6%) | within noise (spread b 0.1, a 0.1) |
| sizes.10000.noop_index_s | 0.0725 | 0.0715 | -0.001 (-1.4%) | within noise (spread b 0.001, a 0.001) |
| sizes.10000.rss_bytes.context_compile | 2.164e+07 | 2.008e+07 | -1.565e+06 (-7.2%) | faster/smaller (spread b 2.62e+05, a 4.92e+04) |
| sizes.10000.rss_bytes.noop_index | 2.371e+07 | 2.116e+07 | -2.548e+06 (-10.7%) | faster/smaller (spread b 0, a 1.64e+04) |
| sizes.10000.rss_bytes.pre_edit_hook | 1.185e+07 | 1.192e+07 | +7.373e+04 (+0.6%) | within noise (spread b 6.55e+04, a 1.64e+04) |
| sizes.10000.rss_bytes.read_hook | 1.353e+07 | 1.361e+07 | +7.373e+04 (+0.5%) | within noise (spread b 3.28e+04, a 1.64e+04) |
| sizes.10000.rss_bytes.search | 1.479e+07 | 1.482e+07 | +2.458e+04 (+0.2%) | within noise (spread b 6.55e+04, a 8.19e+04) |
| sizes.10000.rss_bytes.version | 7.823e+06 | 7.807e+06 | -1.638e+04 (-0.2%) | within noise (spread b 1.64e+04, a 1.64e+04) |
| sizes.100000.after_commit.first_search.p50_ms | 462.2 | 464.4 | +2.15 (+0.5%) | within noise (spread b 8.5, a 1.2) |
| sizes.100000.after_commit.first_search.p95_ms | 464.1 | 465.6 | +1.45 (+0.3%) | within noise (spread b 7.3, a 1.4) |
| sizes.100000.after_commit.second_search.p50_ms | 165 | 160.3 | -4.7 (-2.8%) | faster/smaller (spread b 0.8, a 0.6) |
| sizes.100000.after_commit.second_search.p95_ms | 165.6 | 160.7 | -4.9 (-3.0%) | faster/smaller (spread b 1.3, a 0.3) |
| sizes.100000.clean.context_compile.p50_ms | 369 | 284.1 | -84.95 (-23.0%) | faster/smaller (spread b 2.4, a 1.9) |
| sizes.100000.clean.context_compile.p95_ms | 374.6 | 291 | -83.6 (-22.3%) | faster/smaller (spread b 4.3, a 4.7) |
| sizes.100000.clean.search.p50_ms | 140.4 | 136.2 | -4.25 (-3.0%) | faster/smaller (spread b 1.4, a 0.3) |
| sizes.100000.clean.search.p95_ms | 141.8 | 137.4 | -4.4 (-3.1%) | faster/smaller (spread b 2.3, a 0.1) |
| sizes.100000.cold_index_rss_bytes | 3.924e+07 | 3.923e+07 | -8192 (-0.0%) | within noise (spread b 2.62e+05, a 4.92e+04) |
| sizes.100000.cold_index_s | 20.81 | 24.45 | +3.63 (+17.4%) | SLOWER/LARGER (spread b 0.49, a 0.07) |
| sizes.100000.database_bytes | 5.714e+08 | 5.537e+08 | -1.768e+07 (-3.1%) | faster/smaller (spread b 2.46e+04, a 2.05e+04) |
| sizes.100000.dirty.context_compile.p50_ms | 439.5 | 388 | -51.5 (-11.7%) | faster/smaller (spread b 3, a 0.8) |
| sizes.100000.dirty.context_compile.p95_ms | 447.4 | 394.6 | -52.8 (-11.8%) | faster/smaller (spread b 3.5, a 2.9) |
| sizes.100000.dirty.search.p50_ms | 205.5 | 211.5 | +6 (+2.9%) | SLOWER/LARGER (spread b 2.8, a 3.8) |
| sizes.100000.dirty.search.p95_ms | 221.1 | 238.5 | +17.45 (+7.9%) | SLOWER/LARGER (spread b 2.3, a 1.6) |
| sizes.100000.hooks.after_edit.p50_ms | 241.1 | 228.4 | -12.7 (-5.3%) | faster/smaller (spread b 1.1, a 0.9) |
| sizes.100000.hooks.after_edit.p95_ms | 253.9 | 241.6 | -12.35 (-4.9%) | faster/smaller (spread b 0.1, a 1.6) |
| sizes.100000.hooks.first_after_edit_ms | 275.4 | 269.6 | -5.75 (-2.1%) | faster/smaller (spread b 0.2, a 4.9) |
| sizes.100000.hooks.pre_edit.p50_ms | 6.3 | 6.05 | -0.25 (-4.0%) | faster/smaller (spread b 0, a 0.1) |
| sizes.100000.hooks.pre_edit.p95_ms | 6.8 | 6.4 | -0.4 (-5.9%) | faster/smaller (spread b 0.2, a 0) |
| sizes.100000.hooks.read.p50_ms | 5.9 | 5.9 | +0 (+0.0%) | within noise (spread b 0, a 0) |
| sizes.100000.hooks.read.p95_ms | 6.3 | 6.35 | +0.05 (+0.8%) | within noise (spread b 0, a 0.3) |
| sizes.100000.noop_index_s | 0.4595 | 0.4325 | -0.027 (-5.9%) | faster/smaller (spread b 0.011, a 0.001) |
| sizes.100000.rss_bytes.context_compile | 3.062e+07 | 3.061e+07 | -8192 (-0.0%) | within noise (spread b 3.28e+04, a 1.64e+04) |
| sizes.100000.rss_bytes.noop_index | 6.773e+07 | 6.075e+07 | -6.98e+06 (-10.3%) | faster/smaller (spread b 1.97e+05, a 9.83e+04) |
| sizes.100000.rss_bytes.pre_edit_hook | 1.185e+07 | 1.207e+07 | +2.13e+05 (+1.8%) | within noise (spread b 4.92e+04, a 2.13e+05) |
| sizes.100000.rss_bytes.read_hook | 1.35e+07 | 1.361e+07 | +1.065e+05 (+0.8%) | within noise (spread b 9.83e+04, a 4.92e+04) |
| sizes.100000.rss_bytes.search | 3.062e+07 | 3.062e+07 | +0 (+0.0%) | within noise (spread b 3.28e+04, a 0) |
| sizes.100000.rss_bytes.version | 7.815e+06 | 7.782e+06 | -3.277e+04 (-0.4%) | within noise (spread b 0, a 3.28e+04) |

### django

| metric | before (mean of 2) | after (mean of 2) | change | verdict |
|---|---|---|---|---|
| repository.after_commit.first_search.p50_ms | 317.5 | 316.3 | -1.2 (-0.4%) | within noise (spread b 1.4, a 2) |
| repository.after_commit.first_search.p95_ms | 321.1 | 324.4 | +3.3 (+1.0%) | within noise (spread b 6.7, a 12.5) |
| repository.after_commit.second_search.p50_ms | 228.2 | 227 | -1.25 (-0.5%) | within noise (spread b 2.1, a 0.2) |
| repository.after_commit.second_search.p95_ms | 229.7 | 230.3 | +0.6 (+0.3%) | within noise (spread b 0.6, a 1.2) |
| repository.clean.context_compile.p50_ms | 3537 | 276.2 | -3260 (-92.2%) | faster/smaller (spread b 57.7, a 49.8) |
| repository.clean.context_compile.p95_ms | 3609 | 300 | -3309 (-91.7%) | faster/smaller (spread b 5, a 52.6) |
| repository.clean.search.p50_ms | 315.4 | 241.8 | -73.6 (-23.3%) | faster/smaller (spread b 53.9, a 50.1) |
| repository.clean.search.p95_ms | 325.7 | 249.7 | -76.05 (-23.3%) | faster/smaller (spread b 54.2, a 47.3) |
| repository.cold_index_rss_bytes | 1.187e+08 | 1.184e+08 | -3.359e+05 (-0.3%) | within noise (spread b 4.92e+04, a 5.9e+05) |
| repository.cold_index_s | 1.905 | 1.995 | +0.09 (+4.7%) | within noise (spread b 0.13, a 0.07) |
| repository.database_bytes | 8.093e+07 | 8.2e+07 | +1.075e+06 (+1.3%) | within noise (spread b 8.19e+03, a 5.32e+04) |
| repository.dirty.context_compile.p50_ms | 3531 | 294.9 | -3236 (-91.6%) | faster/smaller (spread b 50.3, a 49.3) |
| repository.dirty.context_compile.p95_ms | 3609 | 326 | -3283 (-91.0%) | faster/smaller (spread b 77, a 57.4) |
| repository.dirty.search.p50_ms | 331.7 | 259.5 | -72.2 (-21.8%) | faster/smaller (spread b 53, a 48.8) |
| repository.dirty.search.p95_ms | 343.4 | 279.6 | -63.85 (-18.6%) | faster/smaller (spread b 53.5, a 59.4) |
| repository.hooks.after_edit.p50_ms | 3587 | 433.9 | -3153 (-87.9%) | faster/smaller (spread b 3.6, a 1.3) |
| repository.hooks.after_edit.p95_ms | 3677 | 448.7 | -3228 (-87.8%) | faster/smaller (spread b 50.8, a 0.4) |
| repository.hooks.first_after_edit_ms | 3615 | 446 | -3169 (-87.7%) | faster/smaller (spread b 23.1, a 2.3) |
| repository.hooks.pre_edit.p50_ms | 6.45 | 6.4 | -0.05 (-0.8%) | within noise (spread b 0.1, a 0) |
| repository.hooks.pre_edit.p95_ms | 6.85 | 6.75 | -0.1 (-1.5%) | within noise (spread b 0.1, a 0.1) |
| repository.hooks.read.p50_ms | 5.9 | 5.85 | -0.05 (-0.8%) | within noise (spread b 0, a 0.1) |
| repository.hooks.read.p95_ms | 6.35 | 6.4 | +0.05 (+0.8%) | within noise (spread b 0.1, a 0.2) |
| repository.noop_index_s | 0.4055 | 0.329 | -0.0765 (-18.9%) | faster/smaller (spread b 0.059, a 0.05) |
| repository.rss_bytes.context_compile | 1.182e+08 | 1.183e+08 | +1.638e+04 (+0.0%) | within noise (spread b 0, a 3.28e+04) |
| repository.rss_bytes.noop_index | 1.183e+08 | 1.183e+08 | -8.192e+04 (-0.1%) | within noise (spread b 0, a 3.28e+04) |
| repository.rss_bytes.pre_edit_hook | 1.188e+07 | 1.203e+07 | +1.556e+05 (+1.3%) | within noise (spread b 3.28e+04, a 2.13e+05) |
| repository.rss_bytes.read_hook | 1.353e+07 | 1.366e+07 | +1.311e+05 (+1.0%) | within noise (spread b 1.31e+05, a 3.28e+04) |
| repository.rss_bytes.search | 1.183e+08 | 1.183e+08 | -4.915e+04 (-0.0%) | within noise (spread b 6.55e+04, a 3.28e+04) |
| repository.rss_bytes.version | 7.807e+06 | 7.799e+06 | -8192 (-0.1%) | within noise (spread b 1.64e+04, a 6.55e+04) |

### terraform

| metric | before (mean of 2) | after (mean of 2) | change | verdict |
|---|---|---|---|---|
| repository.after_commit.first_search.p50_ms | 156.2 | 159.8 | +3.55 (+2.3%) | within noise (spread b 1.8, a 5.5) |
| repository.after_commit.first_search.p95_ms | 164.4 | 168.1 | +3.7 (+2.3%) | within noise (spread b 0, a 7.4) |
| repository.after_commit.second_search.p50_ms | 74.95 | 74.85 | -0.1 (-0.1%) | within noise (spread b 0.1, a 2.9) |
| repository.after_commit.second_search.p95_ms | 81.15 | 84.1 | +2.95 (+3.6%) | within noise (spread b 0.3, a 5.4) |
| repository.clean.context_compile.p50_ms | 304.1 | 311.2 | +7.15 (+2.4%) | within noise (spread b 21.5, a 2) |
| repository.clean.context_compile.p95_ms | 318.4 | 328.5 | +10.05 (+3.2%) | within noise (spread b 20.9, a 3.2) |
| repository.clean.search.p50_ms | 184.3 | 193.8 | +9.5 (+5.2%) | within noise (spread b 18.8, a 0.4) |
| repository.clean.search.p95_ms | 192.8 | 202.8 | +9.9 (+5.1%) | within noise (spread b 21.3, a 1.1) |
| repository.cold_index_rss_bytes | 5.903e+07 | 5.912e+07 | +9.011e+04 (+0.2%) | within noise (spread b 5.9e+05, a 1.85e+06) |
| repository.cold_index_s | 1.585 | 1.71 | +0.125 (+7.9%) | SLOWER/LARGER (spread b 0.03, a 0.02) |
| repository.database_bytes | 7.094e+07 | 7.279e+07 | +1.849e+06 (+2.6%) | SLOWER/LARGER (spread b 2.87e+04, a 6.55e+04) |
| repository.dirty.context_compile.p50_ms | 317.5 | 329.4 | +11.9 (+3.7%) | within noise (spread b 18.3, a 2.1) |
| repository.dirty.context_compile.p95_ms | 334.7 | 347.4 | +12.75 (+3.8%) | within noise (spread b 18.2, a 0.9) |
| repository.dirty.search.p50_ms | 198 | 208.8 | +10.85 (+5.5%) | within noise (spread b 18.8, a 1.5) |
| repository.dirty.search.p95_ms | 210.4 | 219.1 | +8.65 (+4.1%) | within noise (spread b 12.9, a 1.8) |
| repository.hooks.after_edit.p50_ms | 176.6 | 178.9 | +2.25 (+1.3%) | within noise (spread b 0.4, a 1.9) |
| repository.hooks.after_edit.p95_ms | 187.3 | 196.3 | +9.05 (+4.8%) | SLOWER/LARGER (spread b 1.6, a 7.7) |
| repository.hooks.first_after_edit_ms | 185 | 195.2 | +10.25 (+5.5%) | SLOWER/LARGER (spread b 3, a 9.9) |
| repository.hooks.pre_edit.p50_ms | 6.3 | 6.4 | +0.1 (+1.6%) | within noise (spread b 0, a 0) |
| repository.hooks.pre_edit.p95_ms | 6.65 | 6.85 | +0.2 (+3.0%) | SLOWER/LARGER (spread b 0.1, a 0.1) |
| repository.hooks.read.p50_ms | 5.85 | 5.85 | +0 (+0.0%) | within noise (spread b 0.3, a 0.1) |
| repository.hooks.read.p95_ms | 6.55 | 6.25 | -0.3 (-4.6%) | within noise (spread b 0.5, a 0.1) |
| repository.noop_index_s | 0.263 | 0.272 | +0.009 (+3.4%) | within noise (spread b 0.018, a 0) |
| repository.rss_bytes.context_compile | 1.45e+08 | 1.455e+08 | +5.571e+05 (+0.4%) | within noise (spread b 2.11e+06, a 1.64e+04) |
| repository.rss_bytes.noop_index | 2.232e+07 | 2.009e+07 | -2.228e+06 (-10.0%) | faster/smaller (spread b 1.64e+05, a 1.97e+05) |
| repository.rss_bytes.pre_edit_hook | 1.187e+07 | 1.212e+07 | +2.54e+05 (+2.1%) | SLOWER/LARGER (spread b 4.92e+04, a 1.31e+05) |
| repository.rss_bytes.read_hook | 1.354e+07 | 1.362e+07 | +8.192e+04 (+0.6%) | within noise (spread b 4.92e+04, a 8.19e+04) |
| repository.rss_bytes.search | 1.424e+07 | 1.433e+07 | +9.011e+04 (+0.6%) | within noise (spread b 3.28e+04, a 1.64e+04) |
| repository.rss_bytes.version | 7.799e+06 | 7.782e+06 | -1.638e+04 (-0.2%) | within noise (spread b 0, a 3.28e+04) |

### activity

| metric | before (mean of 2) | after (mean of 2) | change | verdict |
|---|---|---|---|---|
| sizes.10000.activity_rows_after | 5e+04 | 5.009e+04 | +86 (+0.2%) | within noise (spread b 0, a 0) |
| sizes.10000.after_commit.first_search.p50_ms | 79 | 79.05 | +0.05 (+0.1%) | within noise (spread b 4, a 0.3) |
| sizes.10000.after_commit.first_search.p95_ms | 80.65 | 79.95 | -0.7 (-0.9%) | within noise (spread b 2.1, a 0.7) |
| sizes.10000.after_commit.second_search.p50_ms | 37.3 | 36.3 | -1 (-2.7%) | within noise (spread b 1, a 0.2) |
| sizes.10000.after_commit.second_search.p95_ms | 38.2 | 36.55 | -1.65 (-4.3%) | within noise (spread b 2.4, a 0.7) |
| sizes.10000.clean.context_compile.p50_ms | 65.3 | 59 | -6.3 (-9.6%) | faster/smaller (spread b 0.2, a 0) |
| sizes.10000.clean.context_compile.p95_ms | 66.65 | 60.05 | -6.6 (-9.9%) | faster/smaller (spread b 0.9, a 0.3) |
| sizes.10000.clean.search.p50_ms | 33.95 | 33.4 | -0.55 (-1.6%) | within noise (spread b 0.1, a 0) |
| sizes.10000.clean.search.p95_ms | 35.9 | 34.15 | -1.75 (-4.9%) | within noise (spread b 3, a 0.3) |
| sizes.10000.cold_index_rss_bytes | 2.671e+07 | 2.68e+07 | +9.011e+04 (+0.3%) | within noise (spread b 2.46e+05, a 2.62e+05) |
| sizes.10000.cold_index_s | 1.13 | 1.265 | +0.135 (+11.9%) | SLOWER/LARGER (spread b 0.02, a 0.01) |
| sizes.10000.database_bytes | 5.724e+07 | 5.544e+07 | -1.806e+06 (-3.2%) | faster/smaller (spread b 2.87e+04, a 2.87e+04) |
| sizes.10000.dirty.context_compile.p50_ms | 81.45 | 78.3 | -3.15 (-3.9%) | faster/smaller (spread b 0.7, a 0.2) |
| sizes.10000.dirty.context_compile.p95_ms | 87.1 | 84 | -3.1 (-3.6%) | faster/smaller (spread b 0.4, a 0.2) |
| sizes.10000.dirty.search.p50_ms | 49.6 | 51.65 | +2.05 (+4.1%) | within noise (spread b 2.2, a 0.5) |
| sizes.10000.dirty.search.p95_ms | 57.1 | 57.9 | +0.8 (+1.4%) | within noise (spread b 2.2, a 1.8) |
| sizes.10000.hooks.after_edit.p50_ms | 55.5 | 52.65 | -2.85 (-5.1%) | faster/smaller (spread b 0.2, a 0.1) |
| sizes.10000.hooks.after_edit.p95_ms | 61.35 | 60 | -1.35 (-2.2%) | within noise (spread b 0.9, a 2) |
| sizes.10000.hooks.first_after_edit_ms | 67.3 | 65.55 | -1.75 (-2.6%) | faster/smaller (spread b 0.4, a 0.5) |
| sizes.10000.hooks.pre_edit.p50_ms | 6.05 | 5.95 | -0.1 (-1.7%) | within noise (spread b 0.1, a 0.1) |
| sizes.10000.hooks.pre_edit.p95_ms | 6.4 | 6.6 | +0.2 (+3.1%) | within noise (spread b 0.2, a 0.8) |
| sizes.10000.hooks.read.p50_ms | 9.05 | 8.45 | -0.6 (-6.6%) | faster/smaller (spread b 0.1, a 0.1) |
| sizes.10000.hooks.read.p95_ms | 9.65 | 8.85 | -0.8 (-8.3%) | faster/smaller (spread b 0.1, a 0.1) |
| sizes.10000.noop_index_s | 0.072 | 0.0705 | -0.0015 (-2.1%) | faster/smaller (spread b 0, a 0.001) |
| sizes.10000.rss_bytes.context_compile | 2.154e+07 | 2.002e+07 | -1.524e+06 (-7.1%) | faster/smaller (spread b 1.31e+05, a 1.31e+05) |
| sizes.10000.rss_bytes.noop_index | 2.384e+07 | 2.104e+07 | -2.802e+06 (-11.8%) | faster/smaller (spread b 2.62e+05, a 3.28e+04) |
| sizes.10000.rss_bytes.pre_edit_hook | 1.184e+07 | 1.209e+07 | +2.54e+05 (+2.1%) | SLOWER/LARGER (spread b 4.92e+04, a 1.97e+05) |
| sizes.10000.rss_bytes.read_hook | 1.594e+07 | 1.606e+07 | +1.229e+05 (+0.8%) | within noise (spread b 0, a 1.15e+05) |
| sizes.10000.rss_bytes.search | 1.484e+07 | 1.491e+07 | +7.373e+04 (+0.5%) | within noise (spread b 1.64e+04, a 6.55e+04) |
| sizes.10000.rss_bytes.version | 7.832e+06 | 7.774e+06 | -5.734e+04 (-0.7%) | within noise (spread b 0, a 4.92e+04) |
