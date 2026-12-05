#!/usr/bin/env bash
# Reinicia ironbar con la config del dotfiles (launch.sh pone el locale del calendario).
pkill -x ironbar
sleep 0.5
setsid -f "$HOME/.config/ironbar/scripts/launch.sh" >/dev/null 2>&1
