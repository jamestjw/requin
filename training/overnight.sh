#!/bin/bash
# Start or resume a self-play series in the background-safe way, stopping after UNTIL.
# The first call freezes the trainer and fastchess binaries into RUN_DIR.
#
#   training/overnight.sh RUN_DIR UNTIL_UNIX_SECONDS                      # resume
#   training/overnight.sh RUN_DIR UNTIL_UNIX_SECONDS TRAINER FASTCHESS NETWORK RECIPE.json
set -eu
run=$1 until=$2
if [[ $# -eq 6 ]]; then
    mkdir "$run"
    cp "$3" "$run/trainer"
    cp "$4" "$run/fastchess"
    cp "$5" "$run/start.nnue"
    cp "$6" "$run/recipe.json"
fi
cd "$run"
exec >>overnight.log 2>&1
date
if [[ ! -e series/run.json ]]; then
    ./trainer begin series ./fastchess start.nnue recipe.json
fi
if command -v caffeinate >/dev/null; then
    caffeinate -i ./trainer until series ./fastchess "$until"
else
    ./trainer until series ./fastchess "$until"
fi
date
