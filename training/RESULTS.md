# Organic self-play results

Every network descends from zero weights through this project's own games.
Newest results come first.

## Timed series, 1 and 2 January 2027

Promotion requires a fastchess SPRT pass at 1+0.01 against the current champion.

| Generation | Series | Units | W/D/L vs champion | Score |
|---:|---|---:|---:|---:|
|9|timed-20261231|32|190/29/41|78.65%|
|10|timed-20261231|32|235/66/125|62.91%|
|11|timed-20261231|32|178/33/51|74.24%|
|12|timed-20261231|32|310/110/198|59.06%|
|13|timed-20261231|32|346/101/231|58.48%|
|14|lab gate|32|91/5/10|88.21%|
|15|bulk-20270101|32|77/25/32|66.79%|
|16|bulk-20270101|32|141/73/82|59.97%|
|17|bulk-20270101|32|170/90/106|58.74%|
|18|bulk-20270101|32|182/87/121|57.82%|
|19|bulk-20270101|32|346/176/266|55.08%|
|20|bulk-20270101|32|443/245/354|54.27%|
|21|lab gate|64|107/40/61|61.06%|
|22|bulk64-20270101|64|369/237/308|53.34%|
|23|bulk64-20270101|64|310/160/242|54.78%|
|24|full64-20270101|64|106/68/68|57.85%|
|25|full64-20270101|64|361/231/294|53.78%|
|26|full64-20270101|64|230/131/173|55.34%|
|27|full64-20270101|64|283/214/225|54.02%|
|28|lab gate|128|117/48/81|57.32%|
|29|full128b-20270101|128|229/175/184|53.83%|
|30|full128b-20270101|128|277/184/221|54.11%|
|31|full128b-20270101|128|220/136/166|55.17%|
|32|full128b-20270101|128|306/201/241|54.34%|
|33|full128b-20270101|128|340/240/260|54.76%|
|34|full128b-20270101|128|477/386/383|53.77%|
|35|full128b-20270101|128|590/427/485|53.50%|

An SPRT stops early when a candidate is doing well, so these scores overstate
each step. The other four timed-20261231 attempts did not pass. In bulk64-20270101,
attempt 2 was rejected at 50.53% and attempt 4 ended inconclusive at 52.12%
over 2,048 games. All four full64-20270101 attempts passed. They used 24,576 games
each and replayed every shard, up to 8.6M positions. Over 256 games each,
generations 24 to 27 scored 60.35%, 60.94%, 69.92% and 68.16% against generation 23.

full128b-20270101 was the first series after the rebase onto #35. It ran 18
attempts from 8.6M to 33.2M positions, and no promotion game was lost on time.
Four of the first five attempts passed, then three of the other thirteen. Three of
those ended inconclusive after 2,048 games at 52.47%, 51.81% and 51.93%, and
seven were rejected. Over 256 games, generation 35 scored 68.75% against
generation 28, +137 Elo (+105 to +171).

### Ratings against other engines

256 games per row at 2+0.02, on the December 25, 2026 CCRL Blitz scale. The
ranges are 95% match noise only. They leave out the uncertainty of comparing
across hardware and clocks.

| Generation | Opponent | Listed | Score | Estimate |
|---:|---|---:|---:|---:|
|14|Blunder 7.1.0|2387|78.1%|2608 (2566–2656)|
|14|Weiss 1.0|2896|27.5%|2728 (2684–2768)|
|21|Blunder 7.1.0|2387|94.1%|2869 (2803–2971)|
|21|Weiss 1.0|2896|64.5%|2999 (2963–3038)|
|25|Weiss 1.0|2896|73.8%|3076 (3037–3120)|
|25|Weiss 2.0|3319|44.9%|3284 (3250–3316)|
|28|Weiss 2.0|3319|49.6%|3316 (3282–3351)|

On time, Weiss 1.0 lost two games to generation 14, and Weiss 2.0 lost one to
generation 25 and two to generation 28. Scores far
from 50% give less reliable estimates. Weiss 1.0 and 2.0 disagree by about 200
points here, so compare generations through the same opponent.

### Gap to main's network

At 1+0.01 with the same search, generation 28 scored 84/49/379 (21.2%) against
`origin/main`'s bundled network over 512 games: −228 Elo (−259 to −200).
`origin/main` also had the correction history search change from #35, which this
branch then lacked. That network was only an opponent here, never a source of data.

After the rebase onto #35, `main`'s engine played the same engine loading
generation 28. Both used release builds, one thread, 4 MB of hash, and 2+0.02.

|Openings|Games|W/D/L|Score|Elo|
|---|---:|---:|---:|---:|
|Our random eight-ply openings|512|83/48/381|20.9%|−231 (−263 to −203)|
|First 256 of OxRequin's `bin/balanced-2000.epd`|512|30/82/400|13.9%|−317 (−356 to −284)|

The same color won both games in 79 of the 256 random openings and in 23 of
the balanced ones. Lopsided openings hide part of the gap, so later comparisons
with `main` use the balanced openings. That book comes from human openings
screened by Stockfish. It only measures strength and never reaches training or
promotion.

[versus.sh](versus.sh) repeats this match for later champions:

|Generation|W/D/L|Score|Elo vs `main`|
|---:|---:|---:|---:|
|28|30/82/400|13.9%|−317 (−356 to −284)|
|33|34/95/383|15.9%|−289 (−326 to −257)|
|35|36/129/347|19.6%|−245 (−274 to −218)|

### Recipe matches

1,024 games per row at 1+0.01 unless noted, with 95% ranges.

| Change | Against | Elo |
|---|---|---:|
|515k positions, 5% weight on results|Generation 13|+337 (+310, +368)|
|Keep 30% of positions scored at 1,000 cp or more|Keep all|−11 (−27, +6)|
|8 output buckets|1 output|+9 (−7, +25)|
|25% shuffled starts, no castling, early game end|Standard starts|+2 (−14, +19)|
|64 units, fresh weights, 2.06M positions|Generation 19, 32 units|+51 (+34, +67)|
|Evaluations × 0.75|Generation 21|−5 (−20, +10)|
|Evaluations × 1.33|Generation 21|+3 (−12, +18)|
|15% weight on results, same start and data as generation 24|Generation 24, 5% weight|−19 (−34, −4)|
|128 units, fresh weights, 2.53M positions|Generation 23, 64 units|−19 (−37, −1), 820 games|
|128 units, 7.25M positions|Generation 26, 64 units, same data|+42 (+25, +58)|

The 820-game match was cut off by a time limit, not by its score. The later
128-unit network trained in two stages, first on 4.4M positions and then on all
7.25M, so it also had more passes over the data than generation 26's last step.

### What limited progress

- **Training target:** the earlier recipe gave results half the weight with
  about 33,000 positions per attempt. Those networks predicted held-out games
  worse than their parents. A 5% weight and far more data fixed that.
- **Data volume:** two 128-unit networks took the same number of training steps,
  one on the newest 1.3M positions and one on all 2.5M. Their errors on a
  held-out batch were 0.030958 and 0.030418. One 64-unit generation lowers the same
  error by about 0.0001, so `full64.json` generates six times as many games
  per attempt and replays every shard.
- **Width:** 64 and 128 units tied on held-out error throughout, yet 128 units
  lost at 2.5M positions and won clearly at 7.25M. Held-out error alone does not
  settle a recipe. The 15% result weight also predicted games better and played worse.
- **Schedule:** twice the epochs or twice the learning rate changed held-out error
  by less than 0.00004.

## Fixed-depth series: seed 20261231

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

### Width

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

### Timed comparison with origin/main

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

#### 32-unit trajectory against Blunder 5.0.0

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

### Extreme-score sampling pilot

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
