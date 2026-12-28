# Requin

Requin is a UCI chess engine written in Rust. It is a port of
[OxRequin](https://github.com/jamestjw/oxrequin) commit `a28d27d`, and it keeps
only the NNUE evaluation. It searches the same tree as OxRequin, node for node,
at about twice the speed.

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

## Docker

GitHub Actions publishes `ghcr.io/jamestjw/requin` for amd64 and arm64.

| Git push | Image tags |
| --- | --- |
| `main` | `dev` and `dev-<commit>` |
| a `vX.Y.Z` tag | `X.Y.Z` and `latest` |

A release tag must be greater than every earlier one, and a published version is
never overwritten. The image holds the engine at `/app/engines/requin` and the
3 to 5 piece Syzygy WDL tables at `/app/syzygy`, which the engine uses by
default. It has no opening book.

```sh
docker run --rm -i ghcr.io/jamestjw/requin:dev
```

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

A `go` command without a depth, a clock or a `movetime` works like
`go infinite`. It searches to depth 128 and sends its move after `stop`. A
command that has to wait for the search, such as `position` or `quit`, also
stops it. The engine ignores `nodes`, `mate`, `ponder` and `searchmoves`, so
`go nodes 1000` also searches until `stop`.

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

Both engines search the same tree, so nodes per second compare directly. The
table uses OxRequin commit `727bc5d`, before both engines gained futility
pruning. These are medians of alternating runs with one thread, to depth 12 on
the ten positions in `tools/compare.py`. Each run is 6.17 million nodes. The
machine was a Ryzen 7 7800X3D with about half of its threads busy with other
work, so compare the ratios and not the absolute speeds.

| Engine | Nodes per second | Instructions per node | Cycles per node |
| --- | --- | --- | --- |
| OxRequin | 2.9 million | 2955 | 1540 |
| Requin, first port with the same algorithms | 5.0 million | 1707 | 880 |
| Requin | 6.4 million | 1303 | 680 |

OxRequin allocates memory at every node, and Requin keeps its nodes on the
stack. The default minor heap of OxRequin's compiler is 8 MB for each thread,
which competes with other programs for the shared cache. When the machine was
fully loaded, OxRequin fell to 1.5 million nodes per second and Requin to 4.5
million. With a 2 MB heap (`OCAMLRUNPARAM=s=256k`), OxRequin kept 2.25 million
under the same load. The heap size made no difference to the table above.

With futility pruning, the same positions need 4.20 million nodes instead of
6.17 million. On a fully loaded machine, Requin searched 4.2 million nodes per
second, against 1.7 million for OxRequin and 1.9 million with the 2 MB heap.

## License

GPL-3.0-only. See [LICENSE](LICENSE). The search and the move generator descend
from [Stockfish](https://github.com/official-stockfish/Stockfish), copyright
2004 to 2024 the Stockfish developers, through OxRequin. Syzygy probing uses
[shakmaty-syzygy](https://github.com/niklasf/shakmaty).
