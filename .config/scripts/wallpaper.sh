#!/usr/bin/env bash
# Wallpapers para el menú de Walker (~/.config/elephant/menus/wallpaper.lua).
#   wallpaper.sh list            -> "<ruta>\t<miniatura>\t<1 si es el actual>" por cada fondo (el actual primero)
#   wallpaper.sh set <ruta>      -> pone ese fondo (awww) y lo deja fijo
#   wallpaper.sh random          -> pone uno al azar distinto del actual y lo deja fijo
#   wallpaper.sh preview <ruta>  -> vista previa en vivo (la llama Walker al seleccionar un fondo);
#                                   si Walker se cierra sin set/random, vuelve el fondo original
#   wallpaper.sh watch           -> (interno) espera a que Walker se cierre y restaura

WALLS_DIR="$HOME/.config/hypr/walls"
THUMBS_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/wallpaper-thumbs"
STATE="${XDG_RUNTIME_DIR:-/tmp}/wallpaper-preview"
SELF=$(readlink -f "$0")
THEME="$HOME/.config/scripts/theme.py" # en modo auto recalcula los colores con el fondo nuevo

current() {
  awww query 2>/dev/null | sed -n 's/.*currently displaying: image: //p' | head -1
}

walls() {
  find "$WALLS_DIR" -maxdepth 1 -type f \
    \( -iname '*.jpg' -o -iname '*.jpeg' -o -iname '*.png' -o -iname '*.webp' -o -iname '*.gif' \) | sort
}

# Copias reducidas (los originales son de 5K+ y tardan en cargarse):
#   thumb <ruta> icon    -> 320x180 recortada a 16:9, para la lista de Walker
#   thumb <ruta> screen  -> tamaño de pantalla (1920x1080, cubriendo), para la vista previa en vivo
thumb() {
  local src=$1 kind=$2 name dst
  name=$(printf '%s' "$src" | md5sum | cut -c1-16)
  dst="$THUMBS_DIR/$name-$kind.jpg"
  if [[ ! -f $dst || $src -nt $dst ]]; then
    mkdir -p "$THUMBS_DIR"
    if [[ $kind == icon ]]; then
      magick "$src[0]" -thumbnail '320x180^' -gravity center -extent 320x180 -quality 85 "$dst" 2>/dev/null || return 1
    else
      magick "$src[0]" -resize '1920x1080^' -quality 90 "$dst" 2>/dev/null || return 1
    fi
  fi
  printf '%s' "$dst"
}

walker_open() {
  hyprctl layers -j 2>/dev/null | grep -q '"namespace": *"walker"'
}

# Fondo "real": el original guardado si hay una vista previa en curso.
real_current() {
  if [[ -s $STATE/original ]]; then cat "$STATE/original"; else current; fi
}

commit() { # deja fijo lo elegido: el vigilante ya no restaura
  [[ -d $STATE ]] && : > "$STATE/committed"
}

set_wall() {
  [[ -f $1 ]] || { notify-send -a Wallpaper -u critical "Not found" "$1"; exit 1; }
  commit
  awww img --transition-type grow --transition-pos 0.5,0.5 --transition-duration 1 "$1"
  setsid -f "$THEME" apply "$1" </dev/null >/dev/null 2>&1
}

preview() {
  local wall=$1 shown name res
  [[ -f $wall ]] || exit 0
  mkdir -p "$STATE"

  # Primera vista previa de esta apertura de Walker: guarda el fondo y arranca el vigilante.
  if ! { [[ -s $STATE/watcher.pid ]] && kill -0 "$(cat "$STATE/watcher.pid")" 2>/dev/null; }; then
    rm -f "$STATE/committed"
    current > "$STATE/original"
    setsid -f "$SELF" watch </dev/null >/dev/null 2>&1
  fi

  # Aplica en segundo plano (Walker espera a que este comando termine) y con un pequeño
  # retraso, para no encadenar transiciones al recorrer la lista rápido.
  printf '%s' "$wall" > "$STATE/target"
  setsid -f bash -c '
    sleep 0.15
    [[ $(cat "$1/target" 2>/dev/null) == "$2" ]] || exit 0
    [[ -e $1/committed ]] && exit 0
    shown=$("$3" thumb "$2" screen) || shown=$2
    [[ $(cat "$1/target" 2>/dev/null) == "$2" ]] || exit 0
    awww img --transition-type fade --transition-duration 0.4 "$shown"
  ' _ "$STATE" "$wall" "$SELF" </dev/null >/dev/null 2>&1

  # Texto del panel de vista previa.
  name=$(basename "$wall")
  res=$(grep -oE '[0-9]{3,5}x[0-9]{3,5}' <<<"$name" | head -1)
  printf '%s\n\n' "${name%.*}"
  [[ -n $res ]] && printf 'Resolution: %s\n' "$res"
  printf 'Size:       %s\n\n' "$(du -h "$wall" | cut -f1)"
  printf 'Live preview on the desktop.\n\n'
  printf 'Enter   set this wallpaper\n'
  printf 'Ctrl+R  random one\n'
  printf 'Esc     close and restore the previous one\n'
}

watch() {
  echo $$ > "$STATE/watcher.pid"
  # Espera a que Walker esté abierto (máx. 3 s) y luego a que se cierre.
  for _ in $(seq 30); do walker_open && break; sleep 0.1; done
  while walker_open; do sleep 0.25; done

  if [[ ! -e $STATE/committed ]]; then
    : > "$STATE/target" # cancela una vista previa pendiente
    orig=$(cat "$STATE/original" 2>/dev/null)
    if [[ -n $orig && -f $orig && $(current) != "$orig" ]]; then
      awww img --transition-type fade --transition-duration 0.4 "$orig"
    fi
  fi
  rm -rf "$STATE"
}

case "${1:-}" in
  list)
    cur=$(real_current)
    # El actual primero: Walker selecciona la primera entrada al abrir y así no cambia el fondo.
    { walls | grep -xF -- "$cur"; walls | grep -vxF -- "$cur"; } | while IFS= read -r w; do
      i=$(thumb "$w" icon) || i=""
      thumb "$w" screen >/dev/null || true
      printf '%s\t%s\t%s\n' "$w" "$i" "$([[ $w == "$cur" ]] && echo 1 || echo 0)"
    done
    ;;
  set)
    set_wall "${2:-}"
    ;;
  random)
    cur=$(real_current)
    commit
    mapfile -t all < <(walls | grep -vxF -- "$cur")
    (( ${#all[@]} )) || mapfile -t all < <(walls)
    (( ${#all[@]} )) || { notify-send -a Wallpaper "No wallpapers in $WALLS_DIR"; exit 1; }
    wall=${all[RANDOM % ${#all[@]}]}
    awww img --transition-type random "$wall"
    setsid -f "$THEME" apply "$wall" </dev/null >/dev/null 2>&1
    ;;
  preview)
    preview "${2:-}"
    ;;
  watch)
    watch
    ;;
  thumb) # interno: thumb <ruta> <icon|screen>
    thumb "${2:-}" "${3:-icon}"
    ;;
  *)
    echo "usage: $0 <list|set <path>|random|preview <path>>" >&2
    exit 1
    ;;
esac
