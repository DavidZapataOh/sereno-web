#!/bin/zsh
# Usage: QUESTION=k ./shots.sh frames...  -> build/d<k>_<frame>.png (light background only when debugging)
cd "$(dirname "$0")"
DEBUG=1 python3 gen.py >/dev/null && for f in "$@"; do rive . --screenshot=build/d${QUESTION:-0}_$f.png --advance=$f >/dev/null 2>&1; done
python3 gen.py >/dev/null && rive . --verify 2>&1 | tail -1
