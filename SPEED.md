# Why Requin is faster than OxRequin

Requin searches almost twice as many nodes per second as OxRequin on one thread.
Both engines search the same tree, so the nodes per second compare directly.

| Engine | Nodes per second | Instructions per node | Cycles per node |
| --- | --- | --- | --- |
| OxRequin `v0.1.37` | 1.6 million | 6332 | 2609 |
| Requin | 3.1 million | 3102 | 1330 |

Each number is a median of 25 runs. Each run searched the ten positions in
`tools/compare.py` to depth 12, which takes 1.78 million nodes. Other programs
kept about 12 of the 16 threads of the Ryzen 7 7800X3D busy, so trust the
ratios more than the absolute speeds.

Do not compare these numbers with the numbers of older versions, because the work
per node has changed:

- Since `v0.1.35`, the search skips many more moves, and a skipped move does not
  count as a node. The search needs fewer nodes for the same depth.
- Since `v0.1.36`, the network has 512 hidden units for each side instead of 128.
- Since `v0.1.37`, the search drops many quiet moves before it sorts them. It also
  corrects the network's scores with the results of earlier searches.

To repeat the comparison, run this command with the path of your OxRequin build:

```sh
python3 tools/compare.py --pairs 25 "OXREQUIN --eval-file networks/oxrequin.nnue" ./target/release/requin
```

## Most of the gain came from the port itself

The first Rust version, commit `778106b`, used the same algorithms as OxRequin
`727bc5d`. It searched 5.0 million nodes per second, and OxRequin searched 2.9
million. The translation alone was therefore 1.7 times as fast. About half of the
CPU threads were busy in those runs, so do not compare them with the table.

Later commits made Requin another 1.3 times as fast without a change to the
search tree. By commit `e4c3718`, it reached 6.4 million nodes per second. These
changes made the difference:

- The network evaluation uses AVX2 instructions.
- The search tests whether a capture loses material only when it is about to
  search that capture.
- The move lists are generated and ranked in place, without copies.
- The network inputs are updated without a branch for captures.

OxRequin `v0.1.33` then made similar changes. It runs about 14% fewer instructions
per node than `v0.1.31`, so the lead of Requin is now smaller.

## OxRequin allocates memory at every node

OxRequin creates new objects on the garbage-collected heap at every node. Requin
keeps the same data on the stack, where the next node reuses the memory. More of
its data therefore stays in the L1 cache. OxRequin `v0.1.37` misses that cache
about 207 times per node, and Requin misses it about 123 times. To count the
misses, run either engine under `perf stat -e L1-dcache-load-misses:u`.

## The default heap size hurts OxRequin on a busy machine

The OxCaml runtime gives each thread a minor heap of 8 MB. That heap competes with
other programs for the shared L3 cache. If you run OxRequin on a busy machine, set
`OCAMLRUNPARAM=s=256k` to use a 2 MB heap.

The gain depends on the other programs. With every thread busy, the smaller heap
made OxRequin 14% to 67% faster in our runs. With half of the threads busy, it
made no difference.
