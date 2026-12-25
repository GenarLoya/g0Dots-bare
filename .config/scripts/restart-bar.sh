#!/usr/bin/env bash
# Reinicia la barra (gpui-shell, ~/.config/gpui-shell). Mata también ironbar por si
# quedó corriendo de antes del cambio.
pkill -x gpui-shell
pkill -x ironbar
pkill -f '/.config/ironbar/scripts/status.sh'  # sus scripts no mueren con ella
sleep 0.5
setsid -f "$HOME/.local/bin/gpui-shell" >/dev/null 2>&1
