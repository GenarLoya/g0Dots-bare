#!/usr/bin/env python3
"""Tema de colores de ironbar, Hyprland, Walker, Ghostty y Zed.

Dos modos (se guarda en ~/.config/theme/mode):
  aura  -> paleta Aura fija: borra los archivos generados y cada programa usa sus
           valores por defecto (Aura, definidos en su propia config)
  auto  -> paleta calculada a partir del fondo de pantalla actual

Uso:
  theme.py apply [fondo]   regenera y recarga (en modo auto usa el fondo dado o el actual)
  theme.py set <aura|auto> cambia de modo y aplica
  theme.py toggle          alterna aura <-> auto
  theme.py mode            imprime el modo actual
  theme.py show [fondo]    imprime la paleta calculada de un fondo (sin escribir nada)

Archivos generados solo en modo auto (no versionados, ver ~/.dotfiles/info/exclude).
Si no existen, cada programa usa Aura:
  ~/.config/ironbar/colors.css              @define-color de la barra
  ~/.config/ironbar/scripts/colors.sh       colores de las barras ■━ de status.sh
  ~/.config/gpui-shell/colors.json          colores de la barra GPUI (la barra vigila el
                                            archivo y se recarga sola)
  ~/.config/walker/themes/dynamic/colors.css
  ~/.config/hypr/modules/colors.lua         bordes de ventana
  ~/.config/ghostty/colors.ghostty          colores de la terminal (si no existe, Ghostty
                                            usa los de su config.ghostty)

Zed es la excepción: su settings.json usa siempre el tema "Dynamic", así que
~/.config/zed/themes/dynamic.json se escribe en los dos modos (en aura, copia de
themes/aura-blur.json con ese nombre). Zed recarga los temas al cambiar el archivo.
"""

import json
import math
import os
import subprocess
import sys
from pathlib import Path

HOME = Path.home()
CONFIG = Path(os.environ.get("XDG_CONFIG_HOME", HOME / ".config"))
MODE_FILE = CONFIG / "theme" / "mode"
CACHE = Path(os.environ.get("XDG_CACHE_HOME", HOME / ".cache")) / "theme"
MODES = ("aura", "auto")

# ----------------------------------------------------------------------------
# Color: sRGB <-> OKLab/OKLCH (lightness y croma perceptuales)
# ----------------------------------------------------------------------------
def hex_to_rgb(h):
    h = h.lstrip("#")
    return tuple(int(h[i:i + 2], 16) / 255 for i in (0, 2, 4))


def rgb_to_hex(rgb):
    return "#" + "".join(f"{round(min(max(c, 0), 1) * 255):02x}" for c in rgb)


def _lin(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def _gam(c):
    return 12.92 * c if c <= 0.0031308 else 1.055 * c ** (1 / 2.4) - 0.055


def rgb_to_oklch(rgb):
    r, g, b = (_lin(c) for c in rgb)
    l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b
    m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b
    s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b
    l, m, s = (math.copysign(abs(x) ** (1 / 3), x) for x in (l, m, s))
    L = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s
    a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s
    bb = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s
    return L, math.hypot(a, bb), math.degrees(math.atan2(bb, a)) % 360


def _oklch_to_rgb_raw(L, C, H):
    a, b = C * math.cos(math.radians(H)), C * math.sin(math.radians(H))
    l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3
    m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3
    s = (L - 0.0894841775 * a - 1.2914855480 * b) ** 3
    r = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s
    g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s
    bl = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
    return r, g, bl


def oklch(L, C, H):
    """OKLCH -> hex, bajando el croma hasta que quepa en sRGB."""
    L = min(max(L, 0), 1)
    while C > 0:
        rgb = _oklch_to_rgb_raw(L, C, H)
        if all(-1e-4 <= c <= 1 + 1e-4 for c in rgb):
            break
        C -= 0.004
    else:
        rgb = _oklch_to_rgb_raw(L, 0, H)
    return rgb_to_hex(tuple(_gam(min(max(c, 0), 1)) for c in rgb))


def hue_dist(a, b):
    d = abs(a - b) % 360
    return min(d, 360 - d)


def mix_hue(a, b, t):
    d = ((b - a + 180) % 360) - 180
    return (a + d * t) % 360


# ----------------------------------------------------------------------------
# Paleta a partir de una imagen
# ----------------------------------------------------------------------------
def image_colors(path):
    """[(peso, (L, C, H))] de los colores dominantes (ImageMagick cuantiza a 24)."""
    out = subprocess.run(
        ["magick", f"{path}[0]", "-resize", "160x160", "-colors", "24", "-depth", "8",
         "-format", "%c", "histogram:info:-"],
        capture_output=True, text=True, check=True,
    ).stdout
    colors = []
    for line in out.splitlines():
        line = line.strip()
        if ":" not in line or "#" not in line:
            continue
        count = int(line.split(":", 1)[0])
        hx = line.split("#", 1)[1][:6]
        colors.append((count, rgb_to_oklch(hex_to_rgb(hx))))
    total = sum(c for c, _ in colors) or 1
    return [(c / total, lch) for c, lch in colors]


def generate(path):
    colors = image_colors(path)
    # Tono de fondo: el color dominante con algo de croma (si todo es gris, el dominante).
    tinted = [(w, lch) for w, lch in colors if lch[1] > 0.02]
    base_h = max(tinted or colors, key=lambda x: x[0])[1][2]
    base_c = max(tinted or colors, key=lambda x: x[0])[1][1]

    # Acento: vistoso (croma) pero también presente (peso), ni muy oscuro ni casi blanco.
    vivid = [(w, lch) for w, lch in colors if lch[1] > 0.04 and 0.25 < lch[0] < 0.95]
    if vivid:
        _, (_, ac, ah) = max(vivid, key=lambda x: x[1][1] ** 1.5 * math.sqrt(x[0]))
        accent_c = min(max(ac * 1.3, 0.11), 0.19)
    else:  # imagen en blanco y negro: acento discreto
        ah, accent_c = base_h, 0.05

    # Colores con nombre (rojo, verde...): tono "canónico" atraído hacia el color de la
    # imagen más cercano, para que conserven su significado pero combinen con el fondo.
    def named(target_h, L, C):
        near = [(hue_dist(lch[2], target_h), w, lch) for w, lch in colors if lch[1] > 0.04]
        near = [n for n in near if n[0] < 40]
        h = target_h
        if near:
            d, _, lch = min(near, key=lambda n: n[0] - n[1] * 40)
            h = mix_hue(target_h, lch[2], 0.6)
        return oklch(L, C, h)

    bg_c = min(base_c, 0.03)
    p = {
        "bg": oklch(0.18, 0, base_h),  # gris neutro, sin tinte del fondo de pantalla
        "surface": oklch(0.215, 0, base_h),
        "border": oklch(0.38, min(accent_c, 0.06), ah),
        "fg": oklch(0.94, min(bg_c, 0.012), base_h),
        "muted": oklch(0.55, min(bg_c, 0.02), base_h),
        "accent": oklch(0.72, accent_c, ah),
        "green": named(165, 0.88, 0.15),
        "orange": named(70, 0.86, 0.12),
        "pink": named(330, 0.78, 0.16),
        "blue": named(220, 0.85, 0.12),
        "cyan": named(195, 0.85, 0.11),
        "red": named(25, 0.70, 0.18),
        "inactive_border": oklch(0.62, min(max(bg_c, 0.03), 0.06), base_h),
    }
    p["cal_title"] = oklch(0.93, 0.04, rgb_to_oklch(hex_to_rgb(p["orange"]))[2])
    p["cal_header"] = p["orange"]
    p["cal_today"] = p["pink"]

    # Degradados de las barras de status.sh (11 pasos, índice = pct*11/100).
    def ramp(a, b, n):
        A, B = rgb_to_oklch(hex_to_rgb(a)), rgb_to_oklch(hex_to_rgb(b))
        out = []
        for i in range(n):
            t = i / (n - 1)
            out.append(oklch(A[0] + (B[0] - A[0]) * t, A[1] + (B[1] - A[1]) * t,
                             mix_hue(A[2], B[2], t))[1:])
        return out

    L_a = rgb_to_oklch(hex_to_rgb(p["accent"]))
    L_r = rgb_to_oklch(hex_to_rgb(p["red"]))
    L_b = rgb_to_oklch(hex_to_rgb(p["blue"]))
    p["cpu"] = ["", ""] + ramp(p["pink"], p["accent"], 6)[:-1] + ramp(
        p["accent"], oklch(L_a[0] - 0.12, L_a[1] + 0.03, L_a[2]), 5)[:4]
    p["mem"] = ["", ""] + ramp(oklch(L_r[0] + 0.12, L_r[1] * 0.5, L_r[2]), p["red"], 6)[:-1] + ramp(
        p["red"], oklch(L_r[0] - 0.08, L_r[1], L_r[2]), 5)[:4]
    p["bat"] = [p["blue"][1:]] + ramp(p["blue"], oklch(L_b[0] - 0.35, L_b[1], L_b[2]), 10)
    return p


# ----------------------------------------------------------------------------
# Estado y fondo actual
# ----------------------------------------------------------------------------
def get_mode():
    try:
        m = MODE_FILE.read_text().strip()
        return m if m in MODES else "aura"
    except OSError:
        return "aura"


def current_wallpaper():
    # Si hay una vista previa en curso (menú de fondos abierto), el fondo "real" es el guardado.
    orig = Path(os.environ.get("XDG_RUNTIME_DIR", "/tmp")) / "wallpaper-preview" / "original"
    if orig.is_file() and orig.read_text().strip():
        return orig.read_text().strip()
    try:
        out = subprocess.run(["awww", "query"], capture_output=True, text=True).stdout
    except OSError:
        return None
    for line in out.splitlines():
        if "image: " in line:
            return line.split("image: ", 1)[1].strip()
    return None


def palette_for(mode, wall=None):
    if mode == "auto":
        wall = wall or current_wallpaper()
        if wall and Path(wall).is_file():
            CACHE.mkdir(parents=True, exist_ok=True)
            st = Path(wall).stat()
            key = CACHE / (Path(wall).name + f".{st.st_size}.{int(st.st_mtime)}.v5.json")
            if key.is_file():
                return json.loads(key.read_text())
            p = generate(wall)
            key.write_text(json.dumps(p))
            return p
    return None  # Aura: los valores por defecto de cada config


# ----------------------------------------------------------------------------
# Salidas por programa
# ----------------------------------------------------------------------------
def write_if_changed(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.is_file() and path.read_text() == text:
        return False
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(text)
    tmp.replace(path)
    return True


GENERATED = [
    CONFIG / "ironbar" / "colors.css",
    CONFIG / "ironbar" / "scripts" / "colors.sh",
    CONFIG / "walker" / "themes" / "dynamic" / "colors.css",
    CONFIG / "hypr" / "modules" / "colors.lua",
    CONFIG / "ghostty" / "colors.ghostty",
    CONFIG / "gpui-shell" / "colors.json",
]


def render(p, mode):
    head = f"/* Generado por ~/.config/scripts/theme.py (modo {mode}). No editar. */\n"
    ironbar_css = head + "".join(
        f"@define-color {k:<12} {v};\n" for k, v in [
            ("black", p["bg"]), ("white", p["fg"]), ("gray", p["muted"]),
            ("purple", p["accent"]), ("green", p["green"]), ("orange", p["orange"]),
            ("pink", p["pink"]), ("blue", p["blue"]), ("red", p["red"]),
            ("cal_title", p["cal_title"]), ("cal_header", p["cal_header"]),
            ("cal_today", p["cal_today"]),
        ])
    status_sh = (
        f"# Generado por ~/.config/scripts/theme.py (modo {mode}). No editar.\n"
        f"ACCENT='{p['accent']}'\n"
        f"CPU_COLORS=({' '.join(repr(c) for c in p['cpu'])})\n"
        f"MEM_COLORS=({' '.join(repr(c) for c in p['mem'])})\n"
        f"BAT_COLORS=({' '.join(repr(c) for c in p['bat'])})\n"
    ).replace('"', "'")
    walker_css = head + "".join(
        f"@define-color {k:<16} {v};\n" for k, v in [
            ("window_bg_color", p["bg"]), ("surface_color", p["surface"]),
            ("accent_bg_color", p["accent"]), ("border_color", f"alpha({p['border']}, 0.8)"),
            ("theme_fg_color", p["fg"]), ("muted_fg_color", p["muted"]),
            ("error_bg_color", p["red"]), ("error_fg_color", p["bg"]),
            ("success_color", p["green"]),
        ])
    hypr_lua = (
        f"-- Generado por ~/.config/scripts/theme.py (modo {mode}). No editar.\n"
        f"return {{\n"
        f'    active_border = "{p["accent"]}",\n'
        f'    inactive_border = "{p["inactive_border"]}",\n'
        f"}}\n"
    )
    ansi = [p["surface"], p["red"], p["green"], p["orange"], p["blue"], p["pink"], p["cyan"],
            p["fg"], p["muted"]]
    ansi += ansi[1:7] + [p["fg"]]  # 9-15: los brillantes, iguales a los normales
    ghostty = (
        f"# Generado por ~/.config/scripts/theme.py (modo {mode}). No editar.\n"
        f"background = {p['bg']}\n"
        f"foreground = {p['fg']}\n"
        f"cursor-color = {p['accent']}\n"
        f"selection-background = {p['border']}\n"
        f"selection-foreground = {p['fg']}\n"
        + "".join(f"palette = {i}={c}\n" for i, c in enumerate(ansi))
    )
    gpui_shell = json.dumps({
        "mode": mode,
        "bg": p["bg"], "fg": p["fg"], "gray": p["muted"], "accent": p["accent"],
        "green": p["green"], "orange": p["orange"], "pink": p["pink"], "blue": p["blue"],
        "red": p["red"], "cal_title": p["cal_title"], "cal_header": p["cal_header"],
        "cal_today": p["cal_today"], "cpu": p["cpu"], "mem": p["mem"], "bat": p["bat"],
    }, indent=2) + "\n"
    return dict(zip(GENERATED, (ironbar_css, status_sh, walker_css, hypr_lua, ghostty, gpui_shell)))


def reload_apps(changed):
    quiet = dict(stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    ironbar_css, status_sh, walker_css, hypr_lua, ghostty, _gpui_shell = GENERATED
    if hypr_lua in changed and os.environ.get("HYPRLAND_INSTANCE_SIGNATURE"):
        # En vivo, sin recargar toda la config: vuelve a ejecutar theme.lua, que lee
        # colors.lua o, si no existe, usa Aura.
        subprocess.run(["hyprctl", "eval", 'dofile(os.getenv("HOME") .. "/.config/hypr/modules/theme.lua")'],
                       **quiet)
    if status_sh in changed:
        # Reinicia los scripts de la barra (status.sh vuelve a leer colors.sh).
        subprocess.run(["ironbar", "reload"], **quiet)
    style = CONFIG / "ironbar" / "style.css"
    if ironbar_css in changed and style.is_file():
        # `ironbar reload` no relee el @import: se reescribe style.css en el mismo archivo
        # (sin cambiar el inodo) para que su recarga automática lo vuelva a cargar todo.
        text = style.read_text()
        with open(style, "r+") as f:
            f.write(text)
            f.truncate()
    if ghostty in changed:
        # Ghostty recarga su config (y colors.ghostty) en todas sus ventanas con SIGUSR2.
        subprocess.run(["pkill", "-USR2", "-x", "ghostty"], **quiet)
    # Walker y gpui-shell vigilan sus archivos del tema y recargan solos.


# ----------------------------------------------------------------------------
# Zed
# ----------------------------------------------------------------------------
ZED_THEMES = CONFIG / "zed" / "themes"
ZED_DYNAMIC = ZED_THEMES / "dynamic.json"
ZED_AURA = ZED_THEMES / "aura-blur.json"
ZED_NAME = "Dynamic"


def shade(hx, dl, cmul=1.0):
    """Mismo tono, luminosidad +dl (OKLCH) y croma multiplicado por cmul."""
    L, C, H = rgb_to_oklch(hex_to_rgb(hx))
    return oklch(L + dl, C * cmul, H)


def render_zed(p):
    bg, surface, fg, muted, acc = p["bg"], p["surface"], p["fg"], p["muted"], p["accent"]
    elevated = shade(surface, 0.03)
    hover, selected = shade(surface, 0.04), shade(surface, 0.08)
    faint = shade(muted, -0.1)
    red, green, orange, blue, pink, cyan = (p[k] for k in ("red", "green", "orange", "blue", "pink", "cyan"))

    def status(color):
        return {"": color, ".background": color + "1a", ".border": color + "4d"}

    st = {
        "background": surface, "background.appearance": "opaque",
        "border": shade(bg, 0.07), "border.variant": shade(bg, 0.05),
        "border.focused": acc, "border.selected": acc, "border.transparent": "#00000000",
        "border.disabled": shade(bg, 0.05),
        "elevated_surface.background": elevated, "surface.background": surface,
        "element.background": surface, "element.hover": hover, "element.active": selected,
        "element.selected": selected, "element.disabled": surface,
        "ghost_element.background": "#00000000", "ghost_element.hover": hover,
        "ghost_element.active": selected, "ghost_element.selected": selected,
        "ghost_element.disabled": "#00000000",
        "drop_target.background": acc + "33",
        "text": fg, "text.muted": muted, "text.placeholder": faint, "text.disabled": faint,
        "text.accent": acc,
        "icon": fg, "icon.muted": muted, "icon.placeholder": faint, "icon.disabled": faint,
        "icon.accent": acc,
        "status_bar.background": surface, "title_bar.background": surface,
        "title_bar.inactive_background": surface, "toolbar.background": bg,
        "tab_bar.background": surface, "tab.inactive_background": surface,
        "tab.active_background": bg,
        "panel.background": surface, "panel.focused_border": acc, "pane.focused_border": acc,
        "pane_group.border": shade(bg, 0.07),
        "scrollbar.thumb.background": fg + "1a", "scrollbar.thumb.hover_background": fg + "33",
        "scrollbar.thumb.border": "#00000000", "scrollbar.track.background": "#00000000",
        "scrollbar.track.border": "#00000000",
        "search.match_background": acc + "40",
        "editor.background": bg, "editor.foreground": fg, "editor.gutter.background": bg,
        "editor.subheader.background": surface,
        "editor.active_line.background": fg + "0d", "editor.highlighted_line.background": acc + "1a",
        "editor.line_number": faint, "editor.active_line_number": fg,
        "editor.invisible": muted + "66", "editor.wrap_guide": fg + "0d",
        "editor.active_wrap_guide": fg + "1a",
        "editor.document_highlight.read_background": acc + "1a",
        "editor.document_highlight.write_background": acc + "26",
        "link_text.hover": acc,
        "terminal.background": bg, "terminal.foreground": fg,
        "terminal.ansi.black": surface, "terminal.ansi.bright_black": muted,
        "terminal.ansi.white": fg, "terminal.ansi.bright_white": fg,
    }
    for name, c in (("red", red), ("green", green), ("yellow", orange), ("blue", blue),
                    ("magenta", pink), ("cyan", cyan)):
        st[f"terminal.ansi.{name}"] = c
        st[f"terminal.ansi.bright_{name}"] = c
    for name, c in (("error", red), ("warning", orange), ("success", green), ("info", blue),
                    ("hint", muted), ("modified", orange), ("created", green), ("deleted", red),
                    ("conflict", orange), ("renamed", blue), ("hidden", muted),
                    ("ignored", muted), ("unreachable", muted), ("predictive", muted)):
        for suffix, v in status(c).items():
            st[name + suffix] = v
    st["players"] = [{"cursor": c, "background": c, "selection": c + "3d"}
                     for c in (acc, blue, green, orange, pink, cyan, red)]

    def tok(color, style=None, weight=None):
        return {"color": color, "font_style": style, "font_weight": weight}

    punct = shade(fg, -0.25, 0.5)
    st["syntax"] = {
        "comment": tok(muted, "italic"), "comment.doc": tok(muted, "italic"),
        "keyword": tok(acc), "preproc": tok(pink), "label": tok(acc),
        "string": tok(green), "string.escape": tok(cyan), "string.regex": tok(cyan),
        "string.special": tok(cyan), "string.special.symbol": tok(orange),
        "text.literal": tok(green),
        "number": tok(orange), "boolean": tok(orange), "constant": tok(orange),
        "variant": tok(orange), "attribute": tok(orange),
        "function": tok(blue), "constructor": tok(cyan), "type": tok(cyan), "enum": tok(cyan),
        "property": tok(red), "tag": tok(pink),
        "variable": tok(fg), "variable.special": tok(pink), "primary": tok(fg),
        "embedded": tok(fg),
        "operator": tok(cyan), "punctuation": tok(punct), "punctuation.bracket": tok(punct),
        "punctuation.delimiter": tok(punct), "punctuation.list_marker": tok(acc),
        "punctuation.special": tok(pink),
        "title": tok(acc, None, 700), "emphasis": tok(acc, "italic"),
        "emphasis.strong": tok(orange, None, 700),
        "link_text": tok(blue), "link_uri": tok(cyan, "italic"),
        "hint": tok(muted, "italic"), "predictive": tok(faint, "italic"),
    }
    theme = {
        "$schema": "https://zed.dev/schema/themes/v0.2.0.json",
        "name": ZED_NAME,
        "author": "~/.config/scripts/theme.py (generado, no editar)",
        "themes": [{"name": ZED_NAME, "appearance": "dark", "style": st}],
    }
    return json.dumps(theme, indent=2) + "\n"


def zed_aura():
    """El tema Aura propio (aura-blur.json) con el nombre "Dynamic"."""
    try:
        theme = json.loads(ZED_AURA.read_text())
    except (OSError, ValueError):
        return None
    theme["name"] = ZED_NAME
    theme["themes"] = theme["themes"][:1]
    theme["themes"][0]["name"] = ZED_NAME
    return json.dumps(theme, indent=2) + "\n"


def apply(wall=None, mode=None, notify=False):
    mode = mode or get_mode()
    p = palette_for(mode, wall)
    if p is None:
        changed = [f for f in GENERATED if f.exists()]
        for f in changed:
            f.unlink()
    else:
        changed = [path for path, text in render(p, mode).items() if write_if_changed(path, text)]
    if changed:
        reload_apps(changed)
    zed = render_zed(p) if p is not None else zed_aura()
    if zed is not None:
        write_if_changed(ZED_DYNAMIC, zed)  # Zed vigila sus temas y recarga solo
    if notify:
        subprocess.run(["notify-send", "-a", "Theme", "-i", "preferences-desktop-theme",
                        "Theme: " + ("Aura" if p is None else "from wallpaper"),
                        "" if p is None else f"Accent {p['accent']}"], stderr=subprocess.DEVNULL)


def set_mode(mode):
    MODE_FILE.parent.mkdir(parents=True, exist_ok=True)
    MODE_FILE.write_text(mode + "\n")
    apply(mode=mode, notify=True)


def main(argv):
    cmd = argv[1] if len(argv) > 1 else "apply"
    arg = argv[2] if len(argv) > 2 else None
    if cmd == "apply":
        apply(arg)
    elif cmd == "set" and arg in MODES:
        set_mode(arg)
    elif cmd == "toggle":
        set_mode("auto" if get_mode() == "aura" else "aura")
    elif cmd == "mode":
        print(get_mode())
    elif cmd == "show":
        p = palette_for("auto", arg)
        if p is None:
            print("No wallpaper", file=sys.stderr)
            return 1
        for k, v in p.items():
            if isinstance(v, str):
                print(f"\x1b[48;2;{';'.join(str(round(c * 255)) for c in hex_to_rgb(v))}m    \x1b[0m {k:<16} {v}")
    else:
        print(__doc__.strip(), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
