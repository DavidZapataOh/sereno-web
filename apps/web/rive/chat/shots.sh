#!/bin/zsh
# Uso: PREGUNTA=k ./shots.sh frames...  -> build/d<k>_<frame>.png (fondo claro solo en depuración)
cd "$(dirname "$0")"
DEBUG=1 python3 gen.py >/dev/null && for f in "$@"; do rive . --screenshot=build/d${PREGUNTA:-0}_$f.png --advance=$f >/dev/null 2>&1; done
python3 gen.py >/dev/null && rive . --verify 2>&1 | tail -1
