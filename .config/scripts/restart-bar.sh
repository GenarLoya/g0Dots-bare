#!/usr/bin/env bash
# Reinicia la barra (gpui-shell, ~/.config/gpui-shell).
pkill -x gpui-shell
sleep 0.5
setsid -f "$HOME/.local/bin/gpui-shell" >/dev/null 2>&1
