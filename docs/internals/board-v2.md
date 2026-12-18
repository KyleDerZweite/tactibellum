# Board V2 pilot

Historical results from the private ML/training pipeline. Training code, experiment reproduction commands and checkpoints moved to the private `tactibellum-cloud` repository (`ml/`). The public client repo does not contain the surrogate trainer.

[Historical reproduction context](../operations/00_development.md#offline-mechcore-surrogate-experiments). Mechcore 35ee93db, simulation build 2386, generator 1, seed 92643040559105. Input SHA-256 `8a124e4b2a4584a9c31bcaf395f87620173583bbafd8e079639e108bdf7d8b9a`.

Of 5,600 candidates, 5,572 yielded distinct seeded layouts (396 local, 5,176 projected from tournament build 2340). Five draws have target 0.5 and are excluded from accuracy. The initial 5,200 rows took 579.9 s. Resume added 372 in 42 s, leaving 28 failed candidates. Ten workers averaged 9.0 boards/s. JSONL took 22.28 MB, gzip 2.01 MB. Expanded replay reproduced damage on one sampled board. The first 16 indices of the original local run reproduced all features and damage using its original input and 256 pairs per round. Consolidated indices cannot substitute for raw indices.

Training, validation and test contained 3,989 / 729 / 854 boards from 1,262 / 224 / 269 matches. The test included 54 local boards and three complete sampled events (Nov 8 Americas, Nov 7 Asia, Oct 29 Americas). All models used PyTorch 2.9.1 on CPU, four threads, seed 42, AdamW, at most 15 epochs. Latency is mean forward time over 30 calls on encoded inputs. Throughput uses batches of 128.

| Model | Accuracy | Brier | Log loss | ECE | Epoch | ms/board (single) | boards/s (batch) |
|---|---:|---:|---:|---:|---:|---:|---:|
| MLP 91 | 64.13% | .22419 | .63927 | .05294 | 4 | .023 | 2,709,582 |
| Spatial MLP | 65.42% | .22248 | .63695 | .04106 | 4 | .027 | 2,575,900 |
| Deep Sets | 51.23% | .25402 | .70208 | .04380 | 1 | .160 | 123,982 |
| Transformer | 52.17% | .25017 | .69506 | .03192 | 3 | .647 | 7,767 |

The spatial MLP adds five position moments. Squad models use identity, level, mirrored depth, lateral position, rotation, techs, equipment and officers. They lack the MLP's catalog aggregates and omit devices and skills. This comparison cannot isolate the effect of architecture alone.

Keep both MLPs for the next experiment. Spatial accuracy improved on tournament boards (63.45% to 64.96%) and fell locally (74.07% to 72.22%). One split and 54 local examples provide weak evidence for live play. Before scaling to 250k, repeat across event splits, collect more independent current-build matches and compare paired legal position changes at fixed seed. Try squad embeddings alongside catalog features. Validate against real outcomes before considering deployment.
