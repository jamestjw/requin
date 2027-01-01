# Train Requin from its own games

[Historical results before the switch to clocks](RESULTS.md)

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
"$small" filter-test target/timed 5 target/filter-a5 "$fast" 32 991205
```

`audit` verifies each completed attempt's `fresh.bin` against its recorded
count and digest. It reports repeated piece placements normalized to the side
to move, score distributions and predicted vs actual points for the favored
side (excluding zero scores). `brierK` is the mean squared error between
`sigmoid(score_cp / K)` and the recorded outcome, with draws worth half.
These are descriptive, position-weighted measures. Positions from one game
share its outcome, and the data is not a separate validation set.

`filter-test` takes a timed run, warm-started attempt number, new output
directory, fastchess path, pair count and seed. It retrains the original
candidate from the archived training file and requires the original network
fingerprint before playing. A second student retains all records below
1,000 absolute centipawns and randomly keeps 30% of the rest. Both use
the same parent, outcome weight and epoch count. Bullet adjusts the batch
size to the record count. The fixed match scores the filtered student
against the control and cannot change the run.

## Optional strength trajectory

The `ratings` command reads promoted attempts and runs a separate fixed
benchmark. It never supplies moves, positions, scores or weights to training.
Use one output directory per lineage and keep it outside all run directories.
The reference is [Blunder 5.0.0](https://github.com/algerbrex/blunder/tree/82e4fd405194a69384df574c9ced4bc5cb55fed6).
Go is only needed to build this external opponent.

```sh
git clone --depth 1 --branch v5.0.0 https://github.com/algerbrex/blunder.git target/blunder5
(cd target/blunder5 && go build -o ../reference5 ./blunder)
nice -n 10 "$small" ratings target/ratings "$fast" target/reference5 target/demo32
```

Supply additional run directories after the first for continuations with
non-overlapping generation numbers. Rerunning checks the saved games and
benchmarks only missing generations, newest first. Keep the same binaries.
For automatic updates, use `watchexec --watch RUN --filter '**/history.tsv'
--on-busy-update queue -- COMMAND` with the ratings command above.

Each network plays the same 32 Requin-generated held-out openings in both
colors at 2 seconds plus 20 ms per move, one game at a time. `trajectory.tsv`
shows W/D/L, score, an approximate rating, and the standard error of the mean
opening-pair score in percentage points. A sweep has no finite rating estimate.
Read `gN/fastchess.log` for match uncertainty. Inspect the PGNs for clock losses.

The rating is `2016 + 400 log10(score / (1 - score))`, using the
[December 25, 2026 CCRL Blitz list](https://computerchess.org.uk/ccrl/404/rating_list_all.html)
for the single-threaded 64-bit reference. CCRL uses the equivalent of
2 minutes plus 1 second per move on an i7-4770K. The local estimate is
useful for broad trends. It cannot account for clock scaling, hardware,
opponent style or the opening distribution, and is not an official rating.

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
