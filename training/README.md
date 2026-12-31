# Train Requin from its own games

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
self-play games per attempt, search depth, training epochs, maximum opening
pairs per test, and seed. Depth two is a quick experiment. Use a deeper search
for a separate series if you want to measure gains at a larger search budget.

## Continue a run

```sh
"$trainer" resume "$run" "$fast" 8
cat "$run/history.tsv"
printf 'uci\nposition startpos\ngo depth 4\n' | "$trainer" engine "$run/champion.nnue"
```

`resume` stops after eight attempts **in total**. A new candidate only becomes
a generation after promotion. To keep running, raise the total. Keep copies of
the trainer and fastchess binaries with any long-lived run before you rebuild.
Keep the run outside Cargo's target directories if you use `cargo clean`.

The trainer locks the run and checks both executables, the zero network,
the reference book, previous game records, network fingerprints, and match
results on resume. It archives an incomplete `pending` directory and repeats
that attempt with the same seed. If a match fails, inspect `pending/fastchess.log`
and `pending/events.ndjson`. A failed attempt cannot replace the champion.
Keep the complete run directory. Each attempt retains the raw samples, shuffled
training file, checkpoints, candidate, openings, PGNs, and match evidence.

## Read the strength history

`history.tsv` gives candidate wins, draws, losses, and score against the
incumbent. A draw counts as half a point. `vs_zero_pct` uses a separate fixed
set of up to 64 pairs against the initial zero network. This comparison can
reach 100% early. For a more informative check, play each promoted network
against its own predecessor on the same new openings at depth three:

```sh
"$trainer" verify "$run" "$fast" 3 64 912350
cat "$run/verify-3-64-912350/scores.tsv"
```

The last three arguments set depth, pairs, and seed. This check never promotes
a network. It uses the completed attempts available when it starts. Repeat the
command to include later generations. Each pair plays the same opening twice
with colors reversed. Inspect each match's `fastchess.log` for the Elo estimate
and uncertainty, and `games.pgn` for the moves and network fingerprints.
These results describe this opening distribution and search depth. Do not
add the Elo estimates from early-stopped matches to estimate absolute strength.

## How promotion works

Both players run the same executable with one thread, a 4 MB hash table, and
the same depth. The trainer passes each network at startup. This build omits
the bundled weights and the bishop-and-knight evaluation. It disables network
changes and tablebase options in UCI. Matches end by chess rules. The trainer
checks the pair order, openings, normal terminations, and both engine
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
