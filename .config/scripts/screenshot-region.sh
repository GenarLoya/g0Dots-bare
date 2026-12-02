#!/usr/bin/env bash
# Captura de una zona de la pantalla y la abre en Satty para anotar.
#   Enter  -> copia al portapapeles, guarda en ~/Pictures/Screenshots y cierra
#   Ctrl+C -> solo copia      Ctrl+S -> solo guarda      Esc -> cierra sin hacer nada
set -euo pipefail

dir="$(xdg-user-dir PICTURES 2>/dev/null || echo "$HOME/Pictures")/Screenshots"
mkdir -p "$dir"

# Si cancelas la selección (Esc / clic derecho), slurp falla y no se abre nada.
geom="$(slurp -d)" || exit 0

# Satty usa libadwaita: forzamos el modo oscuro solo para él.
grim -g "$geom" - | ADW_DEBUG_COLOR_SCHEME=prefer-dark satty \
    --filename - \
    --output-filename "$dir/%Y-%m-%d_%H-%M-%S.png" \
    --copy-command wl-copy \
    --actions-on-enter save-to-clipboard,save-to-file,exit \
    --actions-on-escape exit \
    --initial-tool arrow \
    --disable-notifications
