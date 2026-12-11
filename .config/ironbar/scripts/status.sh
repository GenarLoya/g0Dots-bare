#!/usr/bin/env bash
# Módulos "script" de ironbar que replican los módulos de waybar
# (cpu, memoria, red, bluetooth, volumen, batería) con sus barras ■━.
#
# Uso: status.sh <cpu|mem|net|bt|vol|bat>   (modo watch: imprime una línea por actualización)

set -u

# --- Iconos (Nerd Font) ---
I_MEM=$'\U000F035B'
I_ETH=$'\U000F0200'
I_NET_OFF=$'\U000F092E'
NET_ICONS=($'\U000F092F' $'\U000F091F' $'\U000F0922' $'\U000F0925' $'\U000F0928')
I_BT_OFF=$'\U000F00B2'
I_BT_ON=$'\U000F00B1'
VOL_ICONS=($'' $'' $'')
I_VOL_MUTED=$'\U000F057E'
I_BAT_FULL=$'\U000F0085'
BAT_ICONS=($'\U000F007A' $'\U000F007A' $'\U000F007B' $'\U000F007C' $'\U000F007D' $'\U000F007E' $'\U000F007F' $'\U000F0080' $'\U000F0081' $'\U000F0082' $'\U000F0079')
BAT_CHG_ICONS=($'\U000F089C' $'\U000F089C' $'\U000F0086' $'\U000F0087' $'\U000F0088' $'\U000F089D' $'\U000F0089' $'\U000F089E' $'\U000F008A' $'\U000F008B' $'\U000F0085')

# --- Colores (los genera ~/.config/scripts/theme.py; Aura si aún no existe) ---
ACCENT='#a277ff'
CPU_COLORS=("" "" f694ff e986ff d878ff c56aff b25cff a277ff 9169ff 805bff 6f4dff)
MEM_COLORS=("" "" ffb0b0 ff9a9a ff8484 ff7676 ff6e6e ff6767 f65f5f e65757 d64f4f)
BAT_COLORS=(82e2ff 82e2ff 6fd4f0 5cc6e1 49b8d2 36aac3 269cb4 168ea5 0a8096 037287 016478)
COLORS_FILE="$(dirname "$(readlink -f "$0")")/colors.sh"
[[ -f $COLORS_FILE ]] && . "$COLORS_FILE"

# Índice de icono igual que waybar: pct * n / 100, acotado a n-1.
icon_index() { # pct n
  local i=$(( $1 * $2 / 100 ))
  (( i >= $2 )) && i=$(( $2 - 1 ))
  (( i < 0 )) && i=0
  echo "$i"
}

# Barra de 10 segmentos: <span size='8pt' color='#..'>■■■━━━━━━━</span>
bar() { # idx color
  local idx=$1 color=$2 s="" i
  for ((i = 0; i < 10; i++)); do
    if (( i < idx )); then s+="■"; else s+="━"; fi
  done
  if [[ -n $color ]]; then
    printf "<span size='8pt' color='#%s'>%s</span>" "$color" "$s"
  else
    printf "<span size='8pt'>%s</span>" "$s"
  fi
}

cpu() {
  local a b idle1 total1 idle2 total2 pct idx
  read -r _ a < /proc/stat
  # Marcador inmediato (barra vacía, 0%): la primera medida tarda 2 s y, sin esto, el
  # módulo aparece tarde y desplaza el resto de la barra.
  printf "<span color='$ACCENT'>CPU</span> %s %d%%\n" "$(bar 0 "${CPU_COLORS[0]}")" 0
  while sleep 2; do
    read -r _ b < /proc/stat
    read -r -a x <<< "$a"; read -r -a y <<< "$b"
    idle1=$(( x[3] + x[4] )); total1=0; for v in "${x[@]}"; do total1=$(( total1 + v )); done
    idle2=$(( y[3] + y[4] )); total2=0; for v in "${y[@]}"; do total2=$(( total2 + v )); done
    if (( total2 > total1 )); then
      pct=$(( 100 * ((total2 - total1) - (idle2 - idle1)) / (total2 - total1) ))
    else
      pct=0
    fi
    idx=$(icon_index "$pct" 11)
    printf "<span color='$ACCENT'>CPU</span> %s %d%%\n" "$(bar "$idx" "${CPU_COLORS[idx]}")" "$pct"
    a=$b
  done
}

mem() {
  local total avail used pct idx
  while :; do
    total=$(awk '/^MemTotal:/ {print $2}' /proc/meminfo)
    avail=$(awk '/^MemAvailable:/ {print $2}' /proc/meminfo)
    used=$(( total - avail ))
    pct=$(( 100 * used / total ))
    idx=$(icon_index "$pct" 11)
    printf "<span color='$ACCENT'>MEM</span> %s %sG\n" "$(bar "$idx" "${MEM_COLORS[idx]}")" \
      "$(awk -v u="$used" 'BEGIN { printf "%.1f", u / 1048576 }')"
    sleep 2
  done
}

human_rate() { # bytes/s -> "12.3kB/s" (como {bandwidthDownBytes} de waybar)
  awk -v b="$1" 'BEGIN {
    split("B kB MB GB", u, " "); i = 1
    while (b >= 1000 && i < 4) { b /= 1000; i++ }
    printf "%.1f %s/s", b, u[i]
  }'
}

net() {
  local iface prev cur q pct idx
  prev=""
  while :; do
    iface=$(ip route show default 2>/dev/null | awk 'NR == 1 { for (i = 1; i <= NF; i++) if ($i == "dev") print $(i + 1) }')
    if [[ -z $iface ]]; then
      echo "<span color='$ACCENT'>NET</span> OFF"; prev=""
    elif q=$(awk -v d="$iface:" '$1 == d { print int($3) }' /proc/net/wireless) && [[ -n $q ]]; then
      pct=$(( q * 100 / 70 )); (( pct > 100 )) && pct=100
      idx=$(icon_index "$pct" 5)
      echo "<span color='$ACCENT'>NET</span> ${pct}%"
    else
      cur=$(< "/sys/class/net/$iface/statistics/rx_bytes")
      if [[ -n $prev ]]; then
        echo "<span color='$ACCENT'>NET</span> $(human_rate $(( (cur - prev) / 3 )))"
      else
        echo "<span color='$ACCENT'>NET</span> 0.0 B/s"
      fi
      prev=$cur
    fi
    sleep 3
  done
}

bt() {
  local powered n
  while :; do
    powered=$(bluetoothctl show 2>/dev/null | awk '/Powered:/ { print $2; exit }')
    if [[ $powered != yes ]]; then
      echo "<span color='$ACCENT'>BT</span> OFF"
    else
      n=$(bluetoothctl devices Connected 2>/dev/null | grep -c '^Device')
      if (( n > 0 )); then echo "<span color='$ACCENT'>BT</span> $n"; else echo "<span color='$ACCENT'>BT</span> ON"; fi
    fi
    sleep 5
  done
}

vol_line() {
  local out v pct idx
  out=$(wpctl get-volume @DEFAULT_AUDIO_SINK@ 2>/dev/null) || { echo "<span color='$ACCENT'>VOL</span> MUTE"; return; }
  if [[ $out == *MUTED* ]]; then echo "<span color='$ACCENT'>VOL</span> MUTE"; return; fi
  v=${out#Volume: }; v=${v%% *}
  pct=$(awk -v v="$v" 'BEGIN { printf "%d", v * 100 + 0.5 }')
  idx=$(icon_index "$pct" 3)
  echo "<span color='$ACCENT'>VOL</span> ${pct}%"
}

vol() {
  vol_line
  # Reacciona a cambios en vez de sondear. pactl es hijo directo de este proceso y muere
  # con él (--pdeathsig): al recargar ironbar no quedan procesos huérfanos.
  # Si ironbar muere sin matar este script, se sale en la siguiente comprobación (10 s).
  local fd line rc parent=$PPID
  exec {fd}< <(exec setpriv --pdeathsig KILL pactl subscribe 2>/dev/null)
  while :; do
    if read -r -t 10 -u "$fd" line; then
      [[ $line == *"'change' on sink"* || $line == *"'change' on server"* ]] && vol_line
    else
      rc=$?
      (( rc > 128 )) || break                # pactl terminó
      kill -0 "$parent" 2>/dev/null || exit 0 # ironbar ya no existe
    fi
  done
}

bat() {
  local dir cap status idx icon
  dir=$(ls -d /sys/class/power_supply/BAT* 2>/dev/null | head -1)
  [[ -z $dir ]] && { echo ""; exec sleep infinity; }
  while :; do
    cap=$(< "$dir/capacity"); status=$(< "$dir/status")
    idx=$(icon_index "$cap" 11)
    if [[ $status == Full ]]; then
      echo "<span color='$ACCENT'>BAT</span> FULL"
    else
      if [[ $status == Charging ]]; then icon="<span color='$ACCENT'>BAT</span>+"; else icon="<span color='$ACCENT'>BAT</span>"; fi
      echo "$icon $(bar "$idx" "${BAT_COLORS[idx]}") ${cap}%"
    fi
    sleep 5
  done
}

case "${1:-}" in
  cpu|mem|net|bt|vol|bat) "$1" ;;
  *) echo "usage: $0 <cpu|mem|net|bt|vol|bat>" >&2; exit 1 ;;
esac
