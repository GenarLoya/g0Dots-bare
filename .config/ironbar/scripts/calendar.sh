#!/usr/bin/env bash
# Calendario del mes para el tooltip del reloj.
# Ironbar muestra los tooltips como texto plano (sin Pango), así que el día de
# hoy se marca subrayado con U+0332 (no cambia el ancho de las columnas).

today=$(date +%-d)

cal --color=never | awk -v today="$today" '
  NR <= 2 { print; next }
  /^[[:space:]]*$/ { next }
  {
    line = $0
    pat = sprintf("(^| )%2d( |$)", today)
    if (match(line, pat)) {
      pre = substr(line, 1, RSTART - 1)
      seg = substr(line, RSTART, RLENGTH)
      post = substr(line, RSTART + RLENGTH)
      d = sprintf("%d", today)
      u = ""
      for (i = 1; i <= length(d); i++) u = u substr(d, i, 1) "\xcc\xb2"
      sub(d, u, seg)
      line = pre seg post
    }
    out = out (out == "" ? "" : "\n") line
  }
  END { printf "%s", out }
'
