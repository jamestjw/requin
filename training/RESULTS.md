# Organic self-play: seed 20261231

Both series used the [training protocol](README.md) with 384 games per
attempt, depth two, six epochs and a 256-pair SPRT cap. The 128-unit
series ran 16 attempts. Attempts 1–6 and 9 passed H1, attempt 10 reached
H0, and the other eight were inconclusive. Generation seven stayed champion.

Each row compares the promoted 128-unit network to its predecessor. The
depth-three column uses the same 64 held-out pairs each time (seed 912350).

| Generation | Attempt | Depth 2 SPRT score | Depth 3 W/D/L | Depth 3 score |
|---:|---:|---:|---:|---:|
|1|1|94.34%|124/2/2|97.66%|
|2|2|97.46%|128/0/0|100.00%|
|3|3|94.30%|122/3/3|96.48%|
|4|4|75.98%|92/11/25|76.17%|
|5|5|68.90%|78/17/33|67.58%|
|6|6|63.00%|61/19/48|55.08%|
|7|9|65.00%|65/17/46|57.42%|

The last two individual checks have wide uncertainty. In a direct depth-four
match, generation seven scored 175/31/50 against generation five (74.41%,
128 pairs, seed 912353). These games measure relative strength at fixed depth.

The 32-unit series passed H1 on attempts 1–6, 8 and 11. Its other three
attempts were inconclusive. The corresponding depth-three scores against
each predecessor were 98.05%, 100%, 92.97%, 76.17%, 74.61%, 63.67%,
62.89% and 63.28%. Both series together generated 597,677 fresh samples
from 10,368 self-play starts and played 9,906 SPRT games.

## Width

The first 32- and 128-unit students used identical shuffled files of 6,020
positions (SHA-256 `f0248d82e72cba6d3c29e456638abd43f944c80b5d893826a075eff30a986ee7`).
All scores below are for 32 units against 128, at depth three.

| Generations (32 vs 128) | Seed | Pairs | W/D/L | Score |
|---|---:|---:|---:|---:|
|1 vs 1|46131|128|121/52/83|57.42%|
|1 vs 1|480512|128|102/61/93|51.76%|
|6 vs 6|480513|256|228/50/234|49.41%|
|6 vs 7|480514|128|89/31/136|40.82%|
|7 vs 7|480515|256|199/66/247|45.31%|
|8 vs 7|480517|256|224/67/221|50.29%|

The first two rows pool to 54.59% (approximate 95% interval 50.91–58.27%,
using the sample standard error of the 256 opening-pair scores). Repeating
seed 46131 reproduced the same result and counts once. This covers one
training seed. Later generations used their own games. At six attempts each,
the smaller network remained competitive at a quarter of the file size.

At depth four, 32-unit generation seven scored 204/46/262 (44.34%, seed
480516) against 128-unit generation seven. After promotion, 32-unit
generation eight scored 281/39/192 (58.69%, seed 480518) against that
same opponent. Each match used 256 new pairs. The two retained champions
come from attempts 11 and 9 respectively. The cross-series games were
fixed checks, so both series retain their own SPRT champions.

## Timed comparison with origin/main

The comparison used `origin/main` at `4ed790a206b5c794f4615f3a6986c63c1b9802ff`
with its bundled network, built with `cargo +1.95.0 build --release --locked`.
All matches used the same 32 generated openings (seed 2026123105), both
colors, 2 seconds plus 20 ms per move, one thread and 4 MB of hash.
No tablebases or external books were enabled. These games are evaluation
only. The [ratings protocol](README.md#estimate-strength-against-other-engines)
uses the December 25, 2026 CCRL Blitz list as a reference.

| Player | Opponent | Listed Elo | W/D/L | Score | Local estimate |
|---|---|---:|---:|---:|---:|
|main|Blunder 5.0.0|2016|61/2/1|96.88%|Near sweep|
|main|Weiss 1.0|2896|56/4/4|90.63%|3290|
|main|Weiss 2.0|3319|47/5/12|77.34%|3532|
|main|Stockfish 11|3564|27/16/21|54.69%|3597|
|main|Organic generation 11|—|63/1/0|99.22%|Near sweep|
|Organic generation 11|Blunder 5.0.0|2016|38/6/20|64.06%|2116|
|Organic generation 11|Blunder 6.1.0|2105|37/5/22|61.72%|2188|

The two closest references for each player suggest a gap of roughly
1,400 points. Different clocks, hardware, opponents and openings limit
the accuracy of that subtraction. The direct match confirms a large gap
but contains too few points for generation 11 to measure its size reliably.

### 32-unit trajectory against Blunder 5.0.0

The same timed benchmark covered the archived generations and their
timed successors. Generations 9–11 passed timed SPRTs on attempts 1, 2
and 4. The first few scores are too close to zero for stable Elo estimates.

| Generation | W/D/L | Score |
|---:|---:|---:|
|1|1/0/63|1.56%|
|2|0/1/63|0.78%|
|3|4/0/60|6.25%|
|4|5/0/59|7.81%|
|5|10/1/53|16.41%|
|6|12/0/52|18.75%|
|7|7/2/55|12.50%|
|8|19/5/40|33.59%|
|9|24/3/37|39.84%|
|10|26/7/31|46.09%|
|11|38/6/20|64.06%|

## Extreme-score sampling pilot

Across the first five timed attempts (165,353 fresh records), repeated
side-to-move piece placements within each batch ranged from 1.59% to
2.02%. The fraction with absolute search score at least 1,000 cp ranged
from 6.60% to 14.43%. Of the seven scales tested, 200 minimized squared
outcome error on four batches and 300 on the fifth.

On attempt 5, a filter test (since replaced by the `lab` commands)
reproduced the original control exactly and reduced the training set
from 32,416 to 29,150 records. At 1+0.01, seed 991205, the filtered
student scored 23 wins, 20 draws and 21 losses (51.56%, +11 ± 63 Elo).
This is inconclusive. Attempts 3 and 4 failed the control fingerprint
check (1 and 595 differing bytes respectively), so neither went to a
match. The cause of those differences is unresolved. No filter was
enabled in the training loop.
