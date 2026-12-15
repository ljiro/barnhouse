
### synth

| metric | before (mean of 2) | after (mean of 2) | change | verdict |
|---|---|---|---|---|
| sizes.10000.after_commit.first_search.p50_ms | 154.9 | 76.95 | -77.9 (-50.3%) | faster/smaller (spread b 1.9, a 2.7) |
| sizes.10000.after_commit.first_search.p95_ms | 156.1 | 77.55 | -78.5 (-50.3%) | faster/smaller (spread b 2.3, a 3.3) |
| sizes.10000.after_commit.second_search.p50_ms | 37.85 | 35.75 | -2.1 (-5.5%) | within noise (spread b 2.5, a 1.7) |
| sizes.10000.after_commit.second_search.p95_ms | 38.05 | 36.05 | -2 (-5.3%) | within noise (spread b 2.7, a 1.5) |
| sizes.10000.clean.context_compile.p50_ms | 205.3 | 58.7 | -146.6 (-71.4%) | faster/smaller (spread b 6, a 2.2) |
| sizes.10000.clean.context_compile.p95_ms | 208.8 | 60.25 | -148.6 (-71.1%) | faster/smaller (spread b 3.4, a 0.9) |
| sizes.10000.clean.search.p50_ms | 59.35 | 33 | -26.35 (-44.4%) | faster/smaller (spread b 3.5, a 1.2) |
| sizes.10000.clean.search.p95_ms | 60.45 | 34.25 | -26.2 (-43.3%) | faster/smaller (spread b 2.5, a 2.5) |
| sizes.10000.cold_index_rss_bytes | 2.562e+07 | 2.697e+07 | +1.352e+06 (+5.3%) | SLOWER/LARGER (spread b 4.92e+04, a 1.31e+05) |
| sizes.10000.cold_index_s | 1.095 | 1.295 | +0.2 (+18.3%) | SLOWER/LARGER (spread b 0.01, a 0.01) |
| sizes.10000.database_bytes | 5.471e+07 | 5.85e+07 | +3.793e+06 (+6.9%) | SLOWER/LARGER (spread b 0, a 8.19e+04) |
| sizes.10000.dirty.context_compile.p50_ms | 311 | 69.3 | -241.7 (-77.7%) | faster/smaller (spread b 6.6, a 2.8) |
| sizes.10000.dirty.context_compile.p95_ms | 318.9 | 76.6 | -242.3 (-76.0%) | faster/smaller (spread b 8.9, a 6.2) |
| sizes.10000.dirty.search.p50_ms | 155.8 | 42.5 | -113.3 (-72.7%) | faster/smaller (spread b 6.8, a 1.6) |
| sizes.10000.dirty.search.p95_ms | 168.1 | 50.05 | -118 (-70.2%) | faster/smaller (spread b 4.8, a 1.3) |
| sizes.10000.hooks.after_edit.p50_ms | 310.5 | 39.35 | -271.1 (-87.3%) | faster/smaller (spread b 5.7, a 1.3) |
| sizes.10000.hooks.after_edit.p95_ms | 327.6 | 45.3 | -282.2 (-86.2%) | faster/smaller (spread b 3.1, a 1.6) |
| sizes.10000.hooks.first_after_edit_ms | 429.8 | 51.4 | -378.4 (-88.0%) | faster/smaller (spread b 6.6, a 1.8) |
| sizes.10000.hooks.pre_edit.p50_ms | 6.2 | 5.7 | -0.5 (-8.1%) | faster/smaller (spread b 0.2, a 0.4) |
| sizes.10000.hooks.pre_edit.p95_ms | 6.65 | 5.95 | -0.7 (-10.5%) | faster/smaller (spread b 0.1, a 0.3) |
| sizes.10000.hooks.read.p50_ms | 6.1 | 5.65 | -0.45 (-7.4%) | faster/smaller (spread b 0.2, a 0.3) |
| sizes.10000.hooks.read.p95_ms | 6.45 | 6 | -0.45 (-7.0%) | within noise (spread b 0.3, a 0.6) |
| sizes.10000.noop_index_s | 0.1065 | 0.072 | -0.0345 (-32.4%) | faster/smaller (spread b 0.005, a 0.004) |
| sizes.10000.rss_bytes.context_compile | 5.118e+07 | 1.995e+07 | -3.124e+07 (-61.0%) | faster/smaller (spread b 2.29e+05, a 1.64e+04) |
| sizes.10000.rss_bytes.noop_index | 2.313e+07 | 2.119e+07 | -1.942e+06 (-8.4%) | faster/smaller (spread b 3.93e+05, a 8.19e+04) |
| sizes.10000.rss_bytes.pre_edit_hook | 1.393e+07 | 1.209e+07 | -1.843e+06 (-13.2%) | faster/smaller (spread b 1.64e+04, a 1.64e+05) |
| sizes.10000.rss_bytes.read_hook | 1.333e+07 | 1.347e+07 | +1.393e+05 (+1.0%) | within noise (spread b 8.19e+04, a 6.55e+04) |
| sizes.10000.rss_bytes.search | 2.223e+07 | 1.501e+07 | -7.225e+06 (-32.5%) | faster/smaller (spread b 0, a 2.95e+05) |
| sizes.10000.rss_bytes.version | 7.766e+06 | 7.807e+06 | +4.096e+04 (+0.5%) | within noise (spread b 0, a 1.64e+04) |
| sizes.100000.after_commit.first_search.p50_ms | 1378 | 445.9 | -932.4 (-67.6%) | faster/smaller (spread b 4.2, a 18.8) |
| sizes.100000.after_commit.first_search.p95_ms | 1392 | 455.8 | -935.8 (-67.2%) | faster/smaller (spread b 19.1, a 8.3) |
| sizes.100000.after_commit.second_search.p50_ms | 294.6 | 161.9 | -132.7 (-45.0%) | faster/smaller (spread b 18.1, a 0.6) |
| sizes.100000.after_commit.second_search.p95_ms | 299.3 | 177.6 | -121.8 (-40.7%) | faster/smaller (spread b 19.4, a 23.1) |
| sizes.100000.clean.context_compile.p50_ms | 1819 | 284.8 | -1535 (-84.3%) | faster/smaller (spread b 11.6, a 11) |
| sizes.100000.clean.context_compile.p95_ms | 2203 | 289.1 | -1914 (-86.9%) | faster/smaller (spread b 13.6, a 7.5) |
| sizes.100000.clean.search.p50_ms | 413.6 | 140.4 | -273.2 (-66.1%) | faster/smaller (spread b 14, a 0.2) |
| sizes.100000.clean.search.p95_ms | 419.2 | 142.7 | -276.6 (-66.0%) | faster/smaller (spread b 10.2, a 1.7) |
| sizes.100000.cold_index_rss_bytes | 3.062e+07 | 3.93e+07 | +8.675e+06 (+28.3%) | SLOWER/LARGER (spread b 0, a 8.19e+04) |
| sizes.100000.cold_index_s | 19.34 | 23.41 | +4.065 (+21.0%) | SLOWER/LARGER (spread b 0.85, a 0.98) |
| sizes.100000.database_bytes | 5.531e+08 | 5.847e+08 | +3.164e+07 (+5.7%) | SLOWER/LARGER (spread b 5.73e+04, a 3.69e+04) |
| sizes.100000.dirty.context_compile.p50_ms | 2761 | 300.3 | -2461 (-89.1%) | faster/smaller (spread b 27, a 13) |
| sizes.100000.dirty.context_compile.p95_ms | 3124 | 309.1 | -2815 (-90.1%) | faster/smaller (spread b 10.8, a 12.3) |
| sizes.100000.dirty.search.p50_ms | 1200 | 148.9 | -1051 (-87.6%) | faster/smaller (spread b 41.2, a 3.9) |
| sizes.100000.dirty.search.p95_ms | 1326 | 163.9 | -1162 (-87.6%) | faster/smaller (spread b 17.5, a 4.7) |
| sizes.100000.hooks.after_edit.p50_ms | 2880 | 145.1 | -2735 (-95.0%) | faster/smaller (spread b 25.3, a 4.1) |
| sizes.100000.hooks.after_edit.p95_ms | 2928 | 161.5 | -2766 (-94.5%) | faster/smaller (spread b 74.5, a 0.4) |
| sizes.100000.hooks.first_after_edit_ms | 4177 | 178.2 | -3998 (-95.7%) | faster/smaller (spread b 52.5, a 6.1) |
| sizes.100000.hooks.pre_edit.p50_ms | 13.15 | 6.1 | -7.05 (-53.6%) | faster/smaller (spread b 0.3, a 0.2) |
| sizes.100000.hooks.pre_edit.p95_ms | 15.75 | 6.35 | -9.4 (-59.7%) | faster/smaller (spread b 0.1, a 0.1) |
| sizes.100000.hooks.read.p50_ms | 6.3 | 5.9 | -0.4 (-6.3%) | faster/smaller (spread b 0, a 0.2) |
| sizes.100000.hooks.read.p95_ms | 6.65 | 6.15 | -0.5 (-7.5%) | faster/smaller (spread b 0.1, a 0.3) |
| sizes.100000.noop_index_s | 0.948 | 0.437 | -0.511 (-53.9%) | faster/smaller (spread b 0.028, a 0.02) |
| sizes.100000.rss_bytes.context_compile | 4.6e+08 | 3.065e+07 | -4.294e+08 (-93.3%) | faster/smaller (spread b 1.8e+05, a 3.28e+04) |
| sizes.100000.rss_bytes.noop_index | 7.596e+07 | 6.099e+07 | -1.497e+07 (-19.7%) | faster/smaller (spread b 3.38e+06, a 4.92e+04) |
| sizes.100000.rss_bytes.pre_edit_hook | 1.405e+07 | 1.204e+07 | -2.007e+06 (-14.3%) | faster/smaller (spread b 1.64e+04, a 3.28e+04) |
| sizes.100000.rss_bytes.read_hook | 1.336e+07 | 1.348e+07 | +1.147e+05 (+0.9%) | within noise (spread b 1.15e+05, a 8.19e+04) |
| sizes.100000.rss_bytes.search | 5.325e+07 | 3.061e+07 | -2.264e+07 (-42.5%) | faster/smaller (spread b 1.64e+05, a 0) |
| sizes.100000.rss_bytes.version | 7.774e+06 | 7.832e+06 | +5.734e+04 (+0.7%) | within noise (spread b 1.64e+04, a 0) |

### django

| metric | before (mean of 2) | after (mean of 2) | change | verdict |
|---|---|---|---|---|
| repository.after_commit.first_search.p50_ms | 354.9 | 189.4 | -165.5 (-46.6%) | faster/smaller (spread b 3.6, a 0.6) |
| repository.after_commit.first_search.p95_ms | 382.3 | 190.3 | -192 (-50.2%) | faster/smaller (spread b 4, a 0.5) |
| repository.after_commit.second_search.p50_ms | 155.4 | 92.45 | -63 (-40.5%) | faster/smaller (spread b 0.5, a 0.5) |
| repository.after_commit.second_search.p95_ms | 156.2 | 92.8 | -63.45 (-40.6%) | faster/smaller (spread b 0.7, a 0) |
| repository.clean.context_compile.p50_ms | 3707 | 275.6 | -3431 (-92.6%) | faster/smaller (spread b 51.8, a 37.4) |
| repository.clean.context_compile.p95_ms | 3768 | 299.7 | -3469 (-92.0%) | faster/smaller (spread b 84.8, a 40) |
| repository.clean.search.p50_ms | 486 | 240.6 | -245.4 (-50.5%) | faster/smaller (spread b 47, a 37.9) |
| repository.clean.search.p95_ms | 506.4 | 251.3 | -255.1 (-50.4%) | faster/smaller (spread b 29.5, a 33.2) |
| repository.cold_index_rss_bytes | 5.149e+07 | 5.299e+07 | +1.491e+06 (+2.9%) | SLOWER/LARGER (spread b 2.62e+05, a 1.31e+05) |
| repository.cold_index_s | 1.71 | 1.97 | +0.26 (+15.2%) | SLOWER/LARGER (spread b 0, a 0.04) |
| repository.database_bytes | 7.535e+07 | 8.513e+07 | +9.783e+06 (+13.0%) | SLOWER/LARGER (spread b 5.32e+04, a 7.78e+05) |
| repository.dirty.context_compile.p50_ms | 4067 | 289.1 | -3778 (-92.9%) | faster/smaller (spread b 99.5, a 37) |
| repository.dirty.context_compile.p95_ms | 4313 | 322.2 | -3991 (-92.5%) | faster/smaller (spread b 121, a 25.1) |
| repository.dirty.search.p50_ms | 803 | 254.6 | -548.4 (-68.3%) | faster/smaller (spread b 63.1, a 37.6) |
| repository.dirty.search.p95_ms | 1090 | 280.5 | -809.2 (-74.3%) | faster/smaller (spread b 53.9, a 23.7) |
| repository.hooks.after_edit.p50_ms | 3619 | 295.2 | -3324 (-91.8%) | faster/smaller (spread b 13.7, a 0.7) |
| repository.hooks.after_edit.p95_ms | 4507 | 311.6 | -4196 (-93.1%) | faster/smaller (spread b 38.1, a 0.4) |
| repository.hooks.first_after_edit_ms | 4763 | 311.6 | -4451 (-93.5%) | faster/smaller (spread b 16.4, a 0.4) |
| repository.hooks.pre_edit.p50_ms | 6.4 | 6.3 | -0.1 (-1.6%) | within noise (spread b 0, a 0) |
| repository.hooks.pre_edit.p95_ms | 6.75 | 6.65 | -0.1 (-1.5%) | within noise (spread b 0.1, a 0.1) |
| repository.hooks.read.p50_ms | 6.25 | 5.85 | -0.4 (-6.4%) | faster/smaller (spread b 0.1, a 0.1) |
| repository.hooks.read.p95_ms | 6.65 | 6.2 | -0.45 (-6.8%) | faster/smaller (spread b 0.1, a 0.2) |
| repository.noop_index_s | 0.3725 | 0.339 | -0.0335 (-9.0%) | faster/smaller (spread b 0.009, a 0.032) |
| repository.rss_bytes.context_compile | 3.525e+07 | 3.41e+07 | -1.147e+06 (-3.3%) | faster/smaller (spread b 1.64e+04, a 1.47e+05) |
| repository.rss_bytes.noop_index | 2.179e+07 | 2.042e+07 | -1.368e+06 (-6.3%) | faster/smaller (spread b 6.55e+05, a 1.64e+04) |
| repository.rss_bytes.pre_edit_hook | 1.419e+07 | 1.213e+07 | -2.056e+06 (-14.5%) | faster/smaller (spread b 3.28e+04, a 1.47e+05) |
| repository.rss_bytes.read_hook | 1.336e+07 | 1.344e+07 | +8.192e+04 (+0.6%) | within noise (spread b 1.64e+04, a 2.13e+05) |
| repository.rss_bytes.search | 2.014e+07 | 1.622e+07 | -3.924e+06 (-19.5%) | faster/smaller (spread b 4.92e+04, a 9.83e+04) |
| repository.rss_bytes.version | 7.758e+06 | 7.815e+06 | +5.734e+04 (+0.7%) | within noise (spread b 4.92e+04, a 3.28e+04) |

### terraform

| metric | before (mean of 2) | after (mean of 2) | change | verdict |
|---|---|---|---|---|
| repository.after_commit.first_search.p50_ms | 315.6 | 162.4 | -153.2 (-48.5%) | faster/smaller (spread b 8.2, a 0.3) |
| repository.after_commit.first_search.p95_ms | 437.5 | 168.9 | -268.6 (-61.4%) | faster/smaller (spread b 1.3, a 1.2) |
| repository.after_commit.second_search.p50_ms | 72.8 | 75.9 | +3.1 (+4.3%) | SLOWER/LARGER (spread b 1.2, a 0.2) |
| repository.after_commit.second_search.p95_ms | 134.2 | 82.7 | -51.45 (-38.4%) | faster/smaller (spread b 1.5, a 0.4) |
| repository.clean.context_compile.p50_ms | 495.9 | 315.8 | -180.1 (-36.3%) | faster/smaller (spread b 145, a 0.4) |
| repository.clean.context_compile.p95_ms | 531 | 331.1 | -199.9 (-37.7%) | faster/smaller (spread b 145, a 0.4) |
| repository.clean.search.p50_ms | 236.6 | 195.9 | -40.65 (-17.2%) | within noise (spread b 110, a 1.1) |
| repository.clean.search.p95_ms | 317.4 | 203.3 | -114 (-35.9%) | within noise (spread b 147, a 0.5) |
| repository.cold_index_rss_bytes | 5.938e+07 | 6.047e+07 | +1.081e+06 (+1.8%) | within noise (spread b 1.82e+06, a 1.2e+06) |
| repository.cold_index_s | 1.48 | 1.7 | +0.22 (+14.9%) | SLOWER/LARGER (spread b 0.1, a 0.02) |
| repository.database_bytes | 6.747e+07 | 7.45e+07 | +7.031e+06 (+10.4%) | SLOWER/LARGER (spread b 1.64e+04, a 2.87e+04) |
| repository.dirty.context_compile.p50_ms | 753.8 | 328.1 | -425.7 (-56.5%) | faster/smaller (spread b 201, a 1.4) |
| repository.dirty.context_compile.p95_ms | 913.9 | 345.9 | -568 (-62.1%) | faster/smaller (spread b 221, a 3.4) |
| repository.dirty.search.p50_ms | 511.1 | 210.3 | -300.8 (-58.9%) | faster/smaller (spread b 221, a 0.6) |
| repository.dirty.search.p95_ms | 717 | 221 | -496 (-69.2%) | faster/smaller (spread b 216, a 1) |
| repository.hooks.after_edit.p50_ms | 383.9 | 178.1 | -205.8 (-53.6%) | faster/smaller (spread b 7.1, a 1) |
| repository.hooks.after_edit.p95_ms | 944 | 192.4 | -751.6 (-79.6%) | faster/smaller (spread b 45.3, a 5) |
| repository.hooks.first_after_edit_ms | 944 | 192.4 | -751.6 (-79.6%) | faster/smaller (spread b 45.3, a 5) |
| repository.hooks.pre_edit.p50_ms | 6.15 | 6.3 | +0.15 (+2.4%) | SLOWER/LARGER (spread b 0.1, a 0) |
| repository.hooks.pre_edit.p95_ms | 6.65 | 6.6 | -0.05 (-0.8%) | within noise (spread b 0.3, a 0) |
| repository.hooks.read.p50_ms | 6.55 | 5.8 | -0.75 (-11.5%) | faster/smaller (spread b 0.3, a 0) |
| repository.hooks.read.p95_ms | 7.05 | 6.2 | -0.85 (-12.1%) | faster/smaller (spread b 0.5, a 0.2) |
| repository.noop_index_s | 0.264 | 0.283 | +0.019 (+7.2%) | within noise (spread b 0.07, a 0) |
| repository.rss_bytes.context_compile | 1.464e+08 | 1.462e+08 | -1.475e+05 (-0.1%) | within noise (spread b 1.98e+06, a 1.06e+06) |
| repository.rss_bytes.noop_index | 2.168e+07 | 2.03e+07 | -1.384e+06 (-6.4%) | faster/smaller (spread b 6.72e+05, a 9.83e+04) |
| repository.rss_bytes.pre_edit_hook | 1.409e+07 | 1.203e+07 | -2.056e+06 (-14.6%) | faster/smaller (spread b 3.28e+04, a 8.19e+04) |
| repository.rss_bytes.read_hook | 1.334e+07 | 1.349e+07 | +1.556e+05 (+1.2%) | within noise (spread b 9.83e+04, a 4.92e+04) |
| repository.rss_bytes.search | 1.961e+07 | 1.422e+07 | -5.39e+06 (-27.5%) | faster/smaller (spread b 9.83e+04, a 0) |
| repository.rss_bytes.version | 7.766e+06 | 7.815e+06 | +4.915e+04 (+0.6%) | within noise (spread b 0, a 0) |
