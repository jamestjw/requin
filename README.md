# Requin

Requin is a chess engine written in Rust. It is a port of
[OxRequin](https://github.com/jamestjw/oxrequin), an engine written in OxCaml.
Requin evaluates positions with a neural network (NNUE). Only the mate with
bishop and knight against a lone king uses a formula instead. Requin searches the
same tree as OxRequin `v0.1.37`, node for node, and it searches
[about twice as many nodes per second](SPEED.md).

## Build and run

You need Rust 1.95 or later. To build the engine and search the start position,
run these commands:

```sh
cargo build --release
printf 'position startpos\ngo depth 10\n' | ./target/release/requin
```

The last line of the output is the chosen move, `bestmove e2e4`.

To play against the engine, add `target/release/requin` to a chess GUI that
supports the Universal Chess Interface (UCI). The program contains its network,
so it needs no other files. The [UCI reference](UCI.md) lists the options and the
`go` arguments.

### Train a network from self-play

The [Rust trainer](training/README.md) starts with a network that returns zero
for every position. Requin plays both sides. Bullet trains each candidate on
the CPU. A candidate must beat the current network in paired fastchess games
before it can generate the next generation's data. This build omits the
bundled network, the bishop-and-knight formula, and tablebase lookups.

### Use tables for simple endings

The network learned from positions with six pieces or more, and it misjudges many
simpler endings. In a test at 20 ms per move, Requin mated with a king and a rook
against a king in 2 of 40 games. With Syzygy tables, it mated in all 40. The Docker
image contains the tables. For a local build, download them and set
[`SyzygyPath`](UCI.md#syzygy-tables).

### Build for an older CPU

The default build needs a CPU with AVX2 and BMI2, because `.cargo/config.toml`
sets `target-cpu=x86-64-v3`. For an older x86-64 CPU, run this command:

```sh
RUSTFLAGS="-C target-cpu=x86-64" cargo build --release
```

At run time, that build still uses AVX2 for the network if the CPU has it.

## Docker

The image `ghcr.io/jamestjw/requin` runs on amd64 and arm64. Its Syzygy tables
give the result of every ending with up to five pieces. For 40 of these endings,
they also give the distance to the next capture or pawn move.

## Check a change

1. Run the same checks as the `test` workflow:

	```sh
	cargo fmt --check
	cargo clippy --all-targets -- -D warnings
	cargo test --release
	```

2. If the change must not affect the search, run both benchmarks before and
   after it. Only the values of `nps`, `time`, and `total_time` may differ:

	```sh
	./target/release/requin bench
	./target/release/requin bench rule50
	```

## Compare the speed of two builds

You need Linux, Python 3, and `perf`. Pass the old engine first:

```sh
python3 tools/compare.py OLD_ENGINE NEW_ENGINE
```

The script searches ten positions to depth 12, five times with each engine. It
prints the median and the range of three values: nodes per second, instructions
per node, and cycles per node. If the engines search different trees, the script
prints the first difference and fails.

## License

Requin is licensed under [GPL-3.0-only](LICENSE). Its search and its move
generator come from [Stockfish](https://github.com/official-stockfish/Stockfish)
through OxRequin. Stockfish is copyright 2004 to 2024 the Stockfish developers.
Requin reads Syzygy tables with
[shakmaty-syzygy](https://crates.io/crates/shakmaty-syzygy). The network contains
information from Stockfish's training data, under the terms in
[its notice](networks/NOTICE.md).
