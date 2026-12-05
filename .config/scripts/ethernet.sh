#!/usr/bin/env bash
# Ethernet (systemd-networkd) para el menú WiFi de Walker.
#   ethernet.sh status  -> "<estado>\t<1|0>"  (1 = encendido)
#   ethernet.sh toggle  -> apaga/enciende las interfaces ethernet gestionadas
#
# Requiere permiso de polkit para org.freedesktop.network1.manage-links
# (regla en /etc/polkit-1/rules.d/50-networkd-wheel.rules).

# Interfaces ethernet físicas que networkd gestiona (sin veth/bridges de docker).
links() {
  networkctl list --no-legend --no-pager 2>/dev/null |
    awk '$3 == "ether" && $5 != "unmanaged" && $2 !~ /^veth/ { print $2 }'
}

# Encendido = alguna interfaz no está en estado "off".
is_on() {
  local l state
  for l in $(links); do
    state=$(networkctl list --no-legend --no-pager "$l" 2>/dev/null | awk '{ print $4 }')
    [[ $state != off ]] && return 0
  done
  return 1
}

case "${1:-}" in
  status)
    up=$(networkctl list --no-legend --no-pager 2>/dev/null |
      awk '$3 == "ether" && $4 == "routable" && $2 !~ /^veth/ { printf "%s%s", sep, $2; sep = ", " }')
    if is_on; then
      printf '%s\t1\n' "${up:-Sin cable}"
    else
      printf 'Apagado\t0\n'
    fi
    ;;
  toggle)
    if is_on; then action=down; msg="Ethernet apagado"; else action=up; msg="Ethernet encendido"; fi
    if err=$(networkctl "$action" $(links) 2>&1); then
      notify-send -a Ethernet "$msg" 2>/dev/null
    else
      notify-send -a Ethernet -u critical "Ethernet: error" "$err" 2>/dev/null
      exit 1
    fi
    ;;
  *)
    echo "uso: $0 <status|toggle>" >&2
    exit 1
    ;;
esac
