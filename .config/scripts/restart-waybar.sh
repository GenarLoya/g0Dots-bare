#!/usr/bin/env bash
# Reinicia waybar con la config del dotfiles.
pkill -x waybar
sleep 0.5
setsid -f waybar -c "$HOME/.config/waybar/config.jsonc" -s "$HOME/.config/waybar/style.css" >/dev/null 2>&1
