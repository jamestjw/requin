# Why Requin is faster than OxRequin

Requin searches more than twice as many nodes per second as OxRequin on one
thread. Both engines search the same tree, so the nodes per second compare
directly.

| Engine | Nodes per second | Instructions per node | Cycles per node |
| --- | --- | --- | --- |
| OxRequin `a28d27d` | 1.7 million | 3643 | 2652 |
| OxRequin `a28d27d` with a 2 MB minor heap | 1.9 million | 3691 | 2286 |
| Requin | 4.2 million | 1512 | 1015 |

Each number is a median of five runs. Each run searched the ten positions in
`tools/compare.py` to depth 12, which takes 4.20 million nodes. Other programs
kept every thread of the Ryzen 7 7800X3D busy, so trust the ratios more than the
absolute speeds.

To repeat the comparison, run this command with the path of your OxRequin build:

```sh
python3 tools/compare.py "OXREQUIN --eval-file networks/oxrequin.nnue" ./target/release/requin
```

For the second row, put `env OCAMLRUNPARAM=s=256k` before the path of OxRequin,
inside the quotes.

## Most of the gain came from the port itself

The first Rust version, commit `778106b`, used the same algorithms as OxRequin
`727bc5d`. It searched 5.0 million nodes per second, and OxRequin searched 2.9
million. The translation alone was therefore 1.7 times as fast. About half of the
CPU threads were busy in those runs, so both speeds are higher than in the table.

Later commits made Requin another 1.3 times as fast without a change to the
search tree. By commit `e4c3718`, it reached 6.4 million nodes per second. These
changes made the difference:

- The network evaluation uses AVX2 instructions.
- The search tests whether a capture loses material only when it is about to
  search that capture.
- The move lists are generated and ranked in place, without copies.
- The network inputs are updated without a branch for captures.

## OxRequin allocates memory at every node

OxRequin creates new objects on the garbage-collected heap at every node. Requin
keeps the same data on the stack, where the next node reuses the memory. More of
its data therefore stays in the L1 cache. OxRequin `a28d27d` misses that cache
about 100 times per node, and Requin misses it about 30 times. To count the
misses, run either engine under `perf stat -e L1-dcache-load-misses:u`.

## The default heap size hurts OxRequin on a busy machine

The OxCaml runtime gives each thread a minor heap of 8 MB. That heap competes with
other programs for the shared L3 cache. If you run OxRequin on a busy machine, set
`OCAMLRUNPARAM=s=256k` to use a 2 MB heap.

The gain depends on the other programs. With every thread busy, the smaller heap
made OxRequin 14% to 67% faster in our runs. With half of the threads busy, it
made no difference.
