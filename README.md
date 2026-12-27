# Requin

Requin is a UCI chess engine written in Rust. It is a port of
[OxRequin](https://github.com/jamestjw/oxrequin) commit `727bc5d`, and it keeps
only the NNUE evaluation. It searches the same tree as OxRequin, node for node,
about twice as fast as OxRequin with a tuned garbage collector.

## Build and run

You need Rust 1.95 or later.

```sh
cargo build --release
./target/release/requin
```

The engine speaks UCI on standard input, so any chess GUI can run it. The
bundled network is compiled into the program.

`.cargo/config.toml` builds for `x86-64-v3`, which needs a CPU with AVX2 and
BMI2. To build for older CPUs, run
`RUSTFLAGS="-C target-cpu=x86-64" cargo build --release`. That build still uses
AVX2 for the network when the CPU has it, and it was about 5% slower on a Ryzen
7 7800X3D.

## Options

| UCI option | Default | Meaning |
| --- | --- | --- |
| `Threads` | 1 | Number of search threads |
| `Hash` | 24 | Size of the hash table in MB |
| `Move Overhead` | 30 | Milliseconds kept back on each move |
| `EvalFile` | bundled network | An OxRequin network in the `OXNNUE02`, `OXNNUE03`, or `OXNNUE04` format |
| `SyzygyPath` | none | Directories with Syzygy WDL tables, separated by `:`, or by `;` on Windows |

`--eval-file FILE` and the environment variables `REQUIN_EVAL_FILE` and
`REQUIN_SYZYGY_PATH` set the defaults for `EvalFile` and `SyzygyPath`.

## Check a change

```sh
cargo test --release
./target/release/requin bench
./target/release/requin bench rule50
./target/release/requin perft 5
```

`bench` prints the score, the best move, and the node counts of a fixed set of
searches, in the same format as OxRequin's `bin/bench.exe`. A change that should
only affect speed must leave everything but the times unchanged.

To compare the speed of two builds, run:

```sh
python3 tools/compare.py OLD_ENGINE NEW_ENGINE --depth 12 --pairs 5
```

The script fails if any line of the two searches differs. It alternates the
engines and reports the median and the range of nodes per second, and of
instructions and cycles per node from `perf`.

## Speed against OxRequin

Both engines search the same tree, so nodes per second compare directly. These
are medians of five alternating runs with one thread, to depth 12 on the ten
positions in `tools/compare.py`. Each run is 6.17 million nodes. The machine was
a Ryzen 7 7800X3D that was busy with other work, so compare the ratios and not
the absolute speeds.

| Engine | Nodes per second | Instructions per node | Cycles per node |
| --- | --- | --- | --- |
| OxRequin, `OCAMLRUNPARAM=s=256k` | 2.25 million | 2990 | 1951 |
| Requin, first port with the same algorithms | 3.63 million | 1707 | 1206 |
| Requin | 4.54 million | 1300 | 953 |

OxRequin allocates memory at every node, and Requin keeps its nodes on the
stack. The default minor heap of OxRequin's compiler is 8 MB for each thread.
That heap competes with other programs for the shared cache. On this machine,
OxRequin's default speed varied between 1.4 and 2.4 million nodes per second.
The 2 MB heap in the table kept it at 2.2 to 2.3 million.

## License

GPL-3.0-only. See [LICENSE](LICENSE). The search and the move generator descend
from [Stockfish](https://github.com/official-stockfish/Stockfish), copyright
2004 to 2024 the Stockfish developers, through OxRequin. Syzygy probing uses
[shakmaty-syzygy](https://github.com/niklasf/shakmaty).
