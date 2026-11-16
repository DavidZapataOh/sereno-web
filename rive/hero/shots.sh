#!/bin/zsh
# Uso: ./shots.sh frames...  -> build/d<frame>.png con el cielo de fondo (solo depuración)
cd "$(dirname "$0")"
DEBUG=1 python3 gen.py >/dev/null && for f in "$@"; do rive . --screenshot=build/d$f.png --advance=$f ${=EXTRA} >/dev/null 2>&1; done
python3 gen.py >/dev/null && rive . --verify 2>&1 | tail -1
