#!/usr/bin/env bash
# Lanza ironbar con un locale propio (copia de en_US) cuyos días abreviados son
# de una letra (S M T W T F S), para el calendario GTK del reloj.
# El locale compilado vive en ~/.config/ironbar/locale y se genera aquí si falta
# (fuente: ~/.config/ironbar/locale/src/en_US@ironbar).
dir="$HOME/.config/ironbar/locale"

if [[ ! -d $dir/en_US.UTF-8@ironbar || ! -d $dir/en_US.UTF-8 ]]; then
  (
    cd "$dir/src" &&
      localedef -c -i ./en_US@ironbar -f UTF-8 "$dir/en_US.UTF-8@ironbar" &&
      localedef -c -i en_US -f UTF-8 "$dir/en_US.UTF-8"
  ) >/dev/null 2>&1
fi

if [[ -d $dir/en_US.UTF-8@ironbar ]]; then
  export LOCPATH="$dir"
  export LC_TIME="en_US.UTF-8@ironbar"
fi

# ironbar resuelve el @import de style.css (colors.css) relativo al directorio de trabajo.
cd "$HOME/.config/ironbar" || exit 1
exec ironbar "$@"
