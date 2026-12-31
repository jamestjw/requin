# UCI reference

Requin reads UCI commands on standard input and writes its replies on standard
output. It ignores commands that this page does not list.

## Command line

| Command | Action |
| --- | --- |
| `requin` | Reads UCI commands. |
| `requin bench` | Searches the benchmark positions. |
| `requin bench rule50` | Searches some of these positions with several halfmove clocks. |
| `requin perft DEPTH [FEN]` | Counts the positions at a depth. The default position is the start position. |

To use another network, put `--eval-file FILE` before `bench`, or use it alone.

## Options

Set an option with `setoption name NAME value VALUE`. Option names ignore case.
Requin limits a number to the range of its option.

| Option | Default | Values | Meaning |
| --- | --- | --- | --- |
| `Threads` | 1 | 1 to the number of CPU threads | Number of search threads. A new number clears what the engine [learned from earlier searches](#what-the-engine-learns-from-a-search). |
| `Hash` | 24 | 1 to 32768 | Size of the hash table in MB. A new size clears the table. |
| `Move Overhead` | 30 | 0 to 5000 | Milliseconds that the engine subtracts from its time for each move. |
| `Ponder` | `false` | `true` or `false` | Tells the GUI that the engine supports [pondering](#pondering). The value does not change the search. |
| `EvalFile` | `<empty>` | A path or `<empty>` | Network file. `<empty>` selects the network in the program. |
| `SyzygyPath` | `<empty>` | Paths or `<empty>` | Directories with Syzygy tables. `<empty>` disables the tables. |

Two environment variables change the defaults. `REQUIN_EVAL_FILE` sets
`EvalFile`, and `REQUIN_SYZYGY_PATH` sets `SyzygyPath`. `--eval-file` takes
precedence over `REQUIN_EVAL_FILE`. Every path must be valid UTF-8.

### Network files

`EvalFile` accepts the OxRequin formats `OXNNUE02`, `OXNNUE03`, and `OXNNUE04`.
A new network clears the hash table and what the engine
[learned from earlier searches](#what-the-engine-learns-from-a-search). The engine
replies with the BLAKE2b hash of the file. If the file is not valid, the
engine sends an error and keeps the current network.

### What the engine learns from a search

The engine keeps two records from one `go` command to the next:

- **Move history.** Each search thread records which moves did well in its search,
  and it tries those moves first.
- **Evaluation corrections.** The threads share one record of how far the network's
  scores were from the search results. The engine corrects the score of a position
  by the errors in positions with the same pawns, or with the same other pieces of
  one side. A correction is at most one pawn.

`ucinewgame` clears both records and the hash table.

### Syzygy tables

Separate the directories in `SyzygyPath` with `:`, or with `;` on Windows. The
engine reads two kinds of tables:

- `.rtbw` files say whether a position is a win, a draw, or a loss.
- `.rtbz` files give the distance to the next capture or pawn move.

The engine replies with the largest number of pieces that the `.rtbw` files cover.
It skips damaged files and reports how many it skipped.

Before a search, the engine looks up every legal move. If the tables contain all of
these moves and neither side can castle, it searches only the moves that keep the
best result. All safe wins count as equal until a position repeats or the fifty-move
limit is close. After that, the engine searches only the moves that reach a capture,
a pawn move, or mate soonest. Below such a root, it does not use the tables, so it
can tell a short mate from a long one.

In every other search, the engine looks up a position below the root only if all of
these conditions are true:

- The tables cover its number of pieces.
- Its halfmove clock is zero.
- Neither side can castle.

## `position`

`position startpos` and `position fen FEN` set the position. Either one accepts
`moves` and a list of moves. If the FEN or a move is not valid, the engine sends
an error and keeps the previous position.

A castling move names the start square and the end square of the king, such as
`e1g1`.

## `go`

All times are in milliseconds.

| Argument | Meaning |
| --- | --- |
| `depth` | Depth limit, 1 to 128. |
| `movetime` | Time for this move. It takes precedence over the clocks. |
| `wtime`, `btime` | Time left for White and Black. |
| `winc`, `binc` | Increment for White and Black. The default is 0. |
| `movestogo` | Moves until the next time control, 1 to 50. The default is 20. |
| `infinite` | No limit. The engine ignores it if the command has another limit. |
| `ponder` | Searches during the opponent's turn. See [Pondering](#pondering). |

The engine ignores every other argument, including `nodes`, `mate`, and
`searchmoves`. It also ignores a value that is not valid.

If a `go` command has no valid depth, `movetime`, or clock for the side to move,
it works like `go infinite`. For example, `go nodes 1000` has no limit. The engine
then searches to depth 128 at most, and it sends its move only after
[a command stops the search](#commands-during-a-search).

### Time limits

The engine calculates a soft limit and a hard limit. `overhead` is the value of
`Move Overhead`, and every division rounds down.

With `movetime`, both limits are `max(1, movetime - overhead)`. With a clock, the
limits are:

```text
available = max(1, time - overhead)
soft = max(1, min(available / movestogo + increment * 3 / 4, available / 2))
hard = max(soft, min(4 * soft, available / 2))
```

After each depth, the engine stops if twice the elapsed time reaches the soft
limit. From depth 5, the engine adjusts a soft limit that is below the hard
limit:

- A best move that stays the same, or that takes most of the nodes, shortens it.
- A falling score extends it.

At the hard limit, the engine stops in the middle of a depth. It then plays the
best move of the last completed depth. Depth 1 always finishes.

### Pondering

The engine can think during the opponent's turn. `bestmove e2e4 ponder e7e5`
names the reply that the engine expects.

1. The GUI plays `e2e4` and sends the position after `e7e5`. It then sends
   `go ponder` with the usual clock arguments.
2. If the opponent plays `e7e5`, the GUI sends `ponderhit`. The search continues
   with its normal limits.
3. If the opponent plays another move, the GUI sends `stop` and ignores the
   `bestmove`. It then starts a new search.

The engine sends no `bestmove` before `ponderhit` or `stop`. The time limits count
from `go ponder`. If the engine has already used its time when `ponderhit`
arrives, it moves at once.

## Commands during a search

| Command | Effect |
| --- | --- |
| `stop` | Stops the search. The engine sends one `bestmove`. |
| `ponderhit` | Applies the limits of `go ponder` to the search. |
| `isready`, `uci` | The engine replies at once, and the search continues. |
| `position`, `setoption`, `ucinewgame`, `go`, `quit` | The command waits for the search to finish. If the search has no limit or is pondering, the command stops it. |

The end of the input has the same effect as `quit`.

## Search output

The engine sends one `info` line after each depth. It contains these fields:

| Field | Meaning |
| --- | --- |
| `depth` | The completed depth. |
| `seldepth` | The deepest ply that the main thread has reached. |
| `score` | Centipawns (`cp`) or moves to mate (`mate`), for the side to move. |
| `nodes` | Positions searched by all threads. |
| `nps` | Nodes per second. |
| `tthit` | Percentage of hash table lookups that found the position. |
| `cut` | Percentage of nodes that ended early because a move reached the upper score bound (beta). |
| `tbhits` | Positions found in the Syzygy tables. The field is absent if there are none. |
| `pv` | The best line of moves. |

The last line is `bestmove` and the move. `ponder` and the reply that the engine
expects follow if its best line has a second move. If the side to move has no
legal move, the line is `bestmove 0000`.
