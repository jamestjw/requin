#!/bin/bash
# Measure a network against another engine on a fixed opening book. Measures only: never train on these games.
#
#   training/versus.sh OUT_DIR FASTCHESS ENGINE NETWORK OPPONENT BOOK.epd [PAIRS] [CONCURRENCY]
#
# ENGINE and OPPONENT are UCI engines. ENGINE loads NETWORK, and OPPONENT keeps its own.
set -eu
out=$1 pairs=${7:-256} concurrency=${8:-4}
mkdir "$out"
cp "$2" "$out/fastchess"
cp "$3" "$out/engine"
cp "$4" "$out/network.nnue"
cp "$5" "$out/opponent"
cp "$6" "$out/openings.epd"
cd "$out"
if (( $(grep -c . openings.epd) < pairs )); then
    echo "the book has fewer than $pairs openings" >&2
    exit 1
fi
loaded=$(printf 'setoption name EvalFile value %s\nquit\n' "$PWD/network.nnue" | ./engine)
if [[ $loaded != *"info string EvalFile "* || $loaded == *"EvalFile error"* ]]; then
    echo "the engine did not load the network: $loaded" >&2
    exit 1
fi
./fastchess -engine name=network cmd=./engine "option.EvalFile=$PWD/network.nnue" \
    -engine name=opponent cmd=./opponent \
    -each tc=2+0.02 option.Threads=1 option.Hash=4 \
    -rounds "$pairs" -games 2 -concurrency "$concurrency" \
    -openings file=openings.epd format=epd order=sequential \
    -report penta=true -pgnout file=games.pgn append=false >fastchess.log 2>&1
grep -A6 '^Results of' fastchess.log | tail -7
grep -c 'loses on time' fastchess.log | sed 's/^/Losses on time: /'
