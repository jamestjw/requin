# Train Requin from its own games

[Results so far](RESULTS.md)

Run these commands from the repository root. You need Rust 1.95, Git, Make,
and a C++17 compiler for fastchess. The first build fetches the pinned source
dependencies. After that the loop runs offline. It needs no chess data.

```sh
make -C training -j2 fastchess
cargo +1.95.0 build --release --locked --manifest-path training/Cargo.toml
trainer=training/target/release/requin-training
fast=target/fastchess/fastchess
run=target/organic-demo
"$trainer" start "$run" "$fast" 3 384 2 6 256 20261231
```

Use a new directory for `start`. The six numbers set the attempt limit, new
self-play games per attempt, milliseconds per self-play search, training
epochs, maximum opening pairs per test, and seed. All fastchess tournaments
give each player one second plus 10 ms per move (`tc=1+0.01`). Wall-clock
search makes games and weights sensitive to machine load even with a fixed seed.

## Continue a run

```sh
"$trainer" resume "$run" "$fast" 8
cat "$run/history.tsv"
printf 'uci\nposition startpos\ngo movetime 100\n' | "$trainer" engine "$run/champion.nnue"
```

`resume` stops after eight attempts **in total**. A new candidate only becomes
a generation after promotion. To keep running, raise the total. Keep copies of
the trainer and fastchess binaries with any long-lived run before you rebuild.
Keep the run outside Cargo's target directories if you use `cargo clean`.

The trainer locks the run and checks both executables, the initial network,
the reference book, previous game records, network fingerprints, and match
results on resume. It archives an incomplete `pending` directory and repeats
that attempt with the same seed. If a match fails, inspect `pending/fastchess.log`
and `pending/events.ndjson`. A failed attempt cannot replace the champion.
Keep the complete run directory. Each attempt retains the raw samples, shuffled
training file, checkpoints, candidate, openings, PGNs, and match evidence.

## Read the strength history

`history.tsv` gives candidate wins, draws, losses, and score against the
incumbent. A draw counts as half a point. `vs_initial_pct` uses a separate fixed
set of up to 64 pairs against the starting network. This comparison can
reach 100% early. For a more informative check, play each promoted network
against its own predecessor on the same new openings:

```sh
"$trainer" verify "$run" "$fast" 64 912350
cat "$run/verify-1+0.01-64-912350/scores.tsv"
```

The last two arguments set pairs and seed. This check never promotes
a network. It uses the completed attempts available when it starts. Repeat the
command to include later generations. Each pair plays the same opening twice
with colors reversed. Inspect each match's `fastchess.log` for the Elo estimate
and uncertainty, and `games.pgn` for the moves and network fingerprints.
These results describe this opening distribution and time control. Do not
add the Elo estimates from early-stopped matches to estimate absolute strength.

## Compare hidden widths

The default trainer exports 128 units per perspective (197,408 bytes).
Build the 32-unit version (49,376 bytes) separately so both executables
remain available. Check `same_data` before drawing conclusions about width.
With timed self-play, even the first students can receive different records.

```sh
cargo +1.95.0 build --release --locked --manifest-path training/Cargo.toml \
  --features small --target-dir target/build32
small=target/build32/release/requin-training
"$small" start target/demo32 "$fast" 1 384 2 6 256 20261231
"$small" compare target/demo32/attempt-00001 "$run/attempt-00001" \
  target/width-demo "$fast" 128 480512
```

`compare` requires a new output directory. It checks both candidate
fingerprints and excludes baseline and promotion openings through each
specified attempt. `comparison.json` reports the first candidate's score,
whether the shuffled training files matched, and BLAKE2b-256 digests.
Both engines use the same executable. This fixed match cannot promote.
Use the corresponding width's trainer for `verify` and the exact original
binary for `resume`.

## Continue the organic 32-unit generation eight

`continue32` accepts only the archived generation-eight champion identified
by its BLAKE2b-256 fingerprint. The example starts a new timed history with
that network as the baseline and carries forward the 11 previous attempts
for SPRT error budgeting. `start` still begins from zero.

```sh
"$small" continue32 target/timed "$fast" 1 512 4 6 512 20270101 \
  target/organic32/champion.nnue
"$small" until target/timed "$fast" "$end_unix_seconds"
```

Set `end_unix_seconds` to the desired Unix timestamp. The loop checks the
deadline before each attempt and finishes any attempt already in progress.
The timed continuation cycles through four settings after unsuccessful
attempts. A promotion restarts the cycle. With the example settings:

| Consecutive misses modulo 4 | Self-play ms/move | Epochs | Outcome weight |
|---:|---:|---:|---:|
|0|4|6|50%|
|1|8|6|35%|
|2|8|8|65%|
|3|12|6|25%|

The remaining target weight comes from the incumbent's search. Each
`result.json` records the actual settings. Replay also changes across
attempts, so a promotion alone cannot isolate which setting helped.

## Audit saved self-play data

```sh
cargo +1.95.0 run --release --locked --manifest-path training/Cargo.toml \
  --example audit -- target/timed
```

`audit` verifies each completed attempt's `fresh.bin` against its recorded
count and digest. It reports repeated piece placements normalized to the side
to move, score distributions and predicted vs actual points for the favored
side (excluding zero scores). `brierK` is the mean squared error between
`sigmoid(score_cp / K)` and the recorded outcome, with draws worth half.
These are descriptive, position-weighted measures. Positions from one game
share its outcome, and the data is not a separate validation set.

## Network shape

Every network has 768 inputs, one hidden layer shared by both perspectives, and
one linear output layer. Build with `--features small` for 32 hidden units,
`--features medium` for 64, `--features large` for 256, or none for 128. Give each
width its own `--target-dir`. Training writes eight sets of output weights, chosen by piece
count. A parent with one set starts all eight from that set.

## Run a large-batch series

A JSON recipe fixes the settings for every attempt. `begin` records the starting
network's BLAKE2b-256 fingerprint and copies any inherited shards into the run.
`overnight.sh` freezes the binaries into
the run directory, starts the series, and stops after the given time. On a Mac
it also keeps the machine awake.
Call it again with only the first two arguments to resume.

```sh
nohup training/overnight.sh target/bulk "$end_unix_seconds" \
  "$small" "$fast" generation14.nnue training/recipes/bulk32-g14.json \
  older.bin newer.bin &
```

To measure a network against another engine, such as `main`, use `versus.sh`.
The opponent keeps its own network. `main` is measured on the first 256 openings of
OxRequin's `bin/balanced-2000.epd`, which never reach training or promotion:

```sh
training/versus.sh target/g28-v-main "$fast" target/release/requin \
  generation28.nnue /path/to/main/requin balanced-2000.epd
```

[full128.json](recipes/full128.json) is the current recipe, for 128 units. It replays
every shard, because more data has helped more than any other change.
[full64.json](recipes/full64.json) is the same recipe for 64.

| Field | Meaning |
|---|---|
|`games`, `move_ms`|Self-play games per attempt and wall-clock time per move|
|`epochs`, `rate`|Passes over the data and the starting learning rate|
|`outcome_weight`|Share of the target from the game result. The rest is the search score|
|`clean_outcomes`|Use the result only after a game's last random move. Earlier positions learn from the search score alone|
|`extreme_keep`|Share kept of positions scored at least 1,000 cp from equal|
|`replay`|Newest earlier shards added to each attempt, from any champion. Inherited shards count as the oldest|
|`workers`, `concurrency`|Parallel self-play games and parallel match games|

An optional `variety` object changes how training games start and stop. Match
openings stay the same. [variety.json](recipes/variety.json) is an example,
and `lab generate` accepts such a file as its last argument.

| Variety field | Meaning | Default |
|---|---|---|
|`shuffled`|Share of games from Chess960-style back ranks, shuffled separately for each side|0|
|`plies`|Fewest and most random opening plies|8, 8|
|`balance_cp`|Skip openings first scored further from equal than this|Off|
|`decided_cp`, `decided_plies`|Award the game after this many consecutive searches give the same side this lead|Off, 8|
|`finish`|Share of games played out regardless of `decided_cp`|0.1|

Concurrent promotion games may interleave. The checker still verifies every
game and scores complete pairs only, so games cut off by an SPRT decision
do not count.

## Compare recipes

The `lab` commands run beside a series and never change it.

```sh
"$small" lab generate champion.nnue target/data 9 1024 4 4 7000000
"$small" lab fit champion.nnue target/a 20 0.0015 0.05 1.0 21 target/data/00[1-8].bin
"$small" lab loss target/data/000.bin champion.nnue target/a/candidate.nnue
"$small" lab match target/a/candidate.nnue champion.nnue target/a-match "$fast" 512 101 4
```

To try more hidden units without losing what a network has learned, build the wider
trainer and widen the champion. The new units start with random input weights and
zero output weights, so every evaluation stays the same until `fit` trains them:

```sh
"$large" lab widen champion.nnue 256 wide.nnue
"$large" lab fit wide.nnue target/wide 10 0.001 0.05 1.0 256 target/data/*.bin
```

`generate` writes shards of complete games, so a whole shard can be held out.
`fit` takes epochs, learning rate, outcome weight, extreme-score share and seed.
Use `new` as the parent for fresh weights, and `0.05c` instead of `0.05` for
clean outcomes. `loss` reports squared error against
the game result, the search score and their average. Use it to discard weak
recipes. Its last column splits the average by output bucket. Then decide with `match`, which reports Elo and a 95% interval over
opening pairs. `coverage` lists positions, distinct boards, king placements and
results for each output bucket, so check it before adding buckets. Use at least 512 pairs to choose between recipes. `scale` multiplies a network's evaluations,
which tests whether the search margins suit its score range. `gate` takes
the same arguments and runs the first-attempt SPRT.

## Estimate strength against other engines

`rate` plays engines listed in [references.json](references.json) with their
ratings from the [December 25, 2026 CCRL Blitz list](https://computerchess.org.uk/ccrl/404/rating_list_all.html).
It never supplies moves, positions, scores or weights to training.
Build the references yourself and name the binaries after the `file` entries.

```sh
"$small" rate champion.nnue target/rate "$fast" target/references 256 2 2027010101 \
  "Blunder 7.1.0" "Weiss 1.0"
```

Games use Requin-generated held-out openings in both colors at 2 seconds plus
20 ms per move. The rating is `reference + 400 log10(score / (1 - score))`.
Its interval covers match noise only. CCRL uses 2 minutes plus 1 second on an
i7-4770K, so clock, hardware, opponent and opening effects come on top. Use
references that score between about 20% and 80%.

## How promotion works

Both players run the same executable with one thread, a 4 MB hash table, and
the same clock. The trainer passes each network at startup. This build omits
the bundled weights and the bishop-and-knight evaluation. It disables network
changes and tablebase options in UCI. Clock losses count when the recorded
loser and result agree. The trainer checks clocks, pair order, openings,
termination reasons, and both engine
fingerprints against fastchess events and PGNs.

[fastchess](https://github.com/Disservin/fastchess/blob/3d2abf715aaa6420eb5a6810610390be1e9f8743/man.md)
runs a pentanomial sequential probability ratio test on paired results.
The hypotheses are 0 and +25 logistic Elo. Only an H1 decision promotes.
H0 rejects. Reaching the pair limit without a decision keeps the champion.
The +25 figure defines the alternative hypothesis. It does not guarantee a
minimum gain. Attempt `n` starts at 1 and uses `alpha = 0.05 / (n * (n + 1))`
and `beta = 0.05`. The nominal false-positive budgets sum to at most 5% within
one series. Later attempts need more evidence. Restarting a series resets
that budget.

## Where the data comes from

Every game starts from the standard chess position. Requin plays eight seeded
random legal plies. A position hash reserves one eighth of opening positions
for matches. The trainer rejects terminal starts and starts in check. Each
promotion test uses new openings, separate from the fixed reference book.
Later positions can still transpose. The split applies to the opening.

During self-play, Requin sometimes chooses a random legal move through ply
60 with probability 1/12. These moves diversify later positions. The trainer
only records searched quiet moves outside check with non-mate scores. It
discards games still unfinished after 320 plies. `result.json` lists White
wins, draws, Black wins, and discarded games in that order.

The first actor evaluates every position at zero. Requin still uses its usual
move ordering, pruning, and terminal rules. The first student starts with
seeded random weights and learns only from outcomes. Subsequent students
start from the champion's exported tensors with a fresh AdamW optimizer.
Their targets average the outcome and `sigmoid(search_cp / 200)` from the
side to move. The trainer shuffles new examples with up to three previous
batches from the same incumbent. A promotion resets that window.

The [CPU build of Bullet](https://github.com/jw1912/bullet/tree/feab6443fc523c9d349427bca2d5bb3c04369420)
trains 128 shared hidden units per perspective with squared clipped ReLU
and one output. The trainer checks the `OXNNUE02` export against Bullet on
four generated positions before starting a match. To repeat the tests with
the real match runner:

```sh
FASTCHESS="$PWD/$fast" cargo +1.95.0 test --release --locked --manifest-path training/Cargo.toml -- --include-ignored
```
