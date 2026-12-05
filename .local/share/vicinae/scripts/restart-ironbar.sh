#!/usr/bin/env bash
# @vicinae.schemaVersion 1
# @vicinae.title Restart Ironbar
# @vicinae.mode silent
# @vicinae.icon ./bar.svg
# @vicinae.keywords ["ironbar", "restart", "reiniciar", "bar"]
# @vicinae.description Reinicia ironbar (pkill + relanzar con launch.sh del dotfiles)

exec "$HOME/.config/scripts/restart-ironbar.sh"
