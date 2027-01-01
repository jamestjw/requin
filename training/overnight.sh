#!/bin/bash
# Start or resume a self-play series in the background-safe way, stopping after UNTIL.
# The first call freezes the trainer and fastchess binaries into RUN_DIR.
#
#   training/overnight.sh RUN_DIR UNTIL_UNIX_SECONDS                      # resume
#   training/overnight.sh RUN_DIR UNTIL_UNIX_SECONDS TRAINER FASTCHESS NETWORK RECIPE.json [SHARD.bin...]
set -eu
run=$1 until=$2
if [[ $# -ge 6 ]]; then
    mkdir "$run"
    cp "$3" "$run/trainer"
    cp "$4" "$run/fastchess"
    cp "$5" "$run/start.nnue"
    cp "$6" "$run/recipe.json"
    shift 6
    "$run/trainer" begin "$run/series" "$run/fastchess" "$run/start.nnue" "$run/recipe.json" "$@"
fi
cd "$run"
exec >>overnight.log 2>&1
date
if command -v caffeinate >/dev/null; then
    # A Mac that is only half awake ignores -i, so wake it fully and hold system sleep off too.
    caffeinate -u -t 5 &
    caffeinate -ims ./trainer until series ./fastchess "$until"
else
    ./trainer until series ./fastchess "$until"
fi
date
