# Train a Requin network from self-play

Run these commands from the repository root with Rust 1.95 or later. Use a new
output directory for each run. The trainer refuses to overwrite an existing one.

```sh
cargo build --release --locked
cargo run --release --locked --manifest-path training/Cargo.toml -- target/selfplay 2 8 2 2 42
printf 'position startpos\ngo depth 4\n' | target/release/requin --eval-file target/selfplay/g2/network.nnue
```

This example checks the full loop with two generations. Each generation plays
eight games at depth two and trains for two epochs. The seed is 42. The last
command prints `bestmove` with the move Requin chose.

For a larger run, increase the game count first. The trainer holds one
generation's samples in memory while it shuffles them. Each sample uses 32 bytes.

```sh
training/target/release/requin-training target/experiment 2 1000 4 5 43
```

## Inspect a generation

Start with `g1/summary.txt`. Check the game results and the number of positions.
The four counts are White wins, draws, Black wins, and games that hit the ply
limit. The trainer discards unfinished games. If no usable positions remain,
start a new run with more games.

Each generation writes shuffled Bullet records to `train.bin`. Requin plays
both sides after eight random legal plies. The trainer keeps quiet positions
outside check and skips mate scores. Each target gives equal weight to the
game result and `sigmoid(search_cp / 200)`, both from the side to move.

The first generation uses `material.nnue` for search. It counts pawns, knights,
bishops, rooks, and queens at 100, 320, 330, 500, and 900 centipawns.
Each generation starts a fresh student. Only the network that plays the games
carries over. Compare the `student` fingerprint in `g1/summary.txt` with the
`actor` fingerprint in `g2/summary.txt`.

Use `network.nnue` with Requin. It has 128 hidden units per perspective and
one output in `OXNNUE02` format. The engine build still embeds OxRequin's
network. The trainer supplies its own weights for every search.

The [pinned Bullet revision](https://github.com/jw1912/bullet/tree/feab6443fc523c9d349427bca2d5bb3c04369420)
supports CPU training. The trainer has its own Cargo manifest and lockfile.
Run `cargo test --release --locked --manifest-path training/Cargo.toml` to
check that two runs with the same seed produce the same files on your machine.

Small runs test the pipeline. Before you replace a playing network, compare
the candidates in matches on held-out openings with colors reversed.
