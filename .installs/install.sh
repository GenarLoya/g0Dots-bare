#!/bin/bash

# ============================================
# g0Dots Installer
# ============================================

set -e

DOTFILES_URL="https://github.com/GenarLoya/g0Dots-bare.git"
DOTFILES="$HOME/.dotfiles"
LOCAL_BIN="$HOME/.local/bin"
INSTALLS="$HOME/.installs"

echo "=========================================="
echo "  g0Dots Installer"
echo "=========================================="
echo ""

# -------------------------
# 1. Verificar paru
# -------------------------
if ! command -v paru &> /dev/null; then
    echo "⚠️  paru no está instalado."
    read -p "¿Quieres instalarlo? [y/N]: " -n 1 -r
    echo
    if [[ ! $REPLY =~ ^[Yy]$ ]]; then
        echo "Saliendo..."
        exit 1
    fi
    echo "📦 Instalando paru..."
    sudo pacman -S --needed base-devel git
    git clone https://aur.archlinux.org/paru.git /tmp/paru
    cd /tmp/paru && makepkg -si
    cd ~
fi

# -------------------------
# 2. Instalar dependencias
# -------------------------
echo ""
echo "📦 Instalando dependencias..."

# --needed: no reinstala lo que ya está al día.
paru -S --needed --sudoloop - < <(cat << 'EOF'
hyprland
satty
grim
slurp
wl-clipboard
fish
ghostty
nautilus
awww
fastfetch
micro
starship
playerctl
brightnessctl
wireplumber
libpulse
bluez
bluez-utils
iwd
impala
polkit-gnome
ttf-jetbrains-mono-nerd
noto-fonts-emoji
xdg-desktop-portal-hyprland
xdg-desktop-portal-gtk
xdg-utils
walker
elephant-bin
elephant-desktopapplications-bin
elephant-clipboard-bin
elephant-menus-bin
elephant-calc-bin
elephant-websearch-bin
elephant-runner-bin
elephant-providerlist-bin
mako
libnotify
imagemagick
python
rustup
pkgconf
wayland
libxkbcommon
libxcb
libxkbcommon-x11
vulkan-icd-loader
fontconfig
EOF
)

# -------------------------
# 3. Clonar dotfiles si no existen
# -------------------------
if [ ! -d "$DOTFILES" ]; then
    echo ""
    echo "📁 Clonando dotfiles..."
    git clone --bare "$DOTFILES_URL" "$DOTFILES"
    git --git-dir="$DOTFILES" --work-tree="$HOME" checkout 2>&1 || true
    git --git-dir="$DOTFILES" --work-tree="$HOME" checkout main 2>&1 || git --git-dir="$DOTFILES" --work-tree="$HOME" checkout master 2>&1 || true
    git --git-dir="$DOTFILES" config --local status.showUntrackedFiles no
fi

# Archivos por máquina que nunca se suben al repo.
EXCLUDE="$DOTFILES/info/exclude"
mkdir -p "$(dirname "$EXCLUDE")"
for f in .config/machine/machine.env .config/ghostty/machine.ghostty \
         .config/ironbar/locale/en_US.UTF-8 .config/ironbar/locale/en_US.UTF-8@ironbar \
         .config/theme/mode .config/ironbar/colors.css .config/ironbar/scripts/colors.sh \
         .config/walker/themes/dynamic/colors.css .config/hypr/modules/colors.lua \
         .config/ghostty/colors.ghostty .config/zed/themes/dynamic.json \
         .config/gpui-shell/colors.json; do
    grep -qxF "$f" "$EXCLUDE" 2>/dev/null || echo "$f" >> "$EXCLUDE"
done

# -------------------------
# 4. Crear ~/.local/bin y dot alias
# -------------------------
echo ""
echo "🔗 Creando alias 'dot'..."

mkdir -p "$LOCAL_BIN"

cat > "$LOCAL_BIN/dot" << 'DOTEOF'
#!/bin/bash
git --git-dir="$HOME/.dotfiles" --work-tree="$HOME" "$@"
DOTEOF

chmod +x "$LOCAL_BIN/dot"

# Agregar al PATH si no está
if [[ ":$PATH:" != *":$HOME/.local/bin:"* ]]; then
    echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.bashrc"
    echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.config/fish/config.fish"
fi

# -------------------------
# 5. Configuraciones extras
# -------------------------
echo ""
echo "⚙️  Configuraciones..."

# Config por máquina (teclado, tamaño de fuente de la terminal...).
if [ ! -f "$HOME/.config/machine/machine.env" ] && [ -f "$HOME/.config/machine/machine.env.example" ]; then
    cp "$HOME/.config/machine/machine.env.example" "$HOME/.config/machine/machine.env"
    echo "📝 Creado ~/.config/machine/machine.env (ajústalo para esta máquina)"
fi

# Scripts usados por la barra, Walker y los atajos.
chmod +x "$HOME"/.config/scripts/*.sh "$HOME"/.config/scripts/*.py \
         "$HOME"/.config/ironbar/scripts/*.sh 2>/dev/null || true

# Ironbar: locale con días de una letra para el calendario del reloj.
# launch.sh también lo genera si falta; aquí se deja listo de antemano.
IRONBAR_LOCALE="$HOME/.config/ironbar/locale"
if [ -f "$IRONBAR_LOCALE/src/en_US@ironbar" ] && [ ! -d "$IRONBAR_LOCALE/en_US.UTF-8@ironbar" ]; then
    echo "🕒 Generando locale de ironbar..."
    (cd "$IRONBAR_LOCALE/src" \
        && localedef -c -i ./en_US@ironbar -f UTF-8 "$IRONBAR_LOCALE/en_US.UTF-8@ironbar" \
        && localedef -c -i en_US -f UTF-8 "$IRONBAR_LOCALE/en_US.UTF-8") >/dev/null 2>&1 || true
fi

# Barra superior: gpui-shell (Rust + GPUI, ~/.config/gpui-shell) -> ~/.local/bin/gpui-shell.
# La primera compilación tarda varios minutos (GPUI es grande); las siguientes, segundos.
if [ -f "$HOME/.config/gpui-shell/Cargo.toml" ]; then
    echo "🦀 Compilando gpui-shell (la barra)..."
    cargo --version >/dev/null 2>&1 || rustup default stable
    cargo install --path "$HOME/.config/gpui-shell" --locked --root "$HOME/.local"
fi

# Colores de la barra/Hyprland/Walker/Ghostty/Zed (generados, no versionados). Arranca en Aura;
# "Theme: from wallpaper" en Walker los calcula según el fondo.
[ -f "$HOME/.config/theme/mode" ] || { mkdir -p "$HOME/.config/theme"; echo aura > "$HOME/.config/theme/mode"; }
python3 "$HOME/.config/scripts/theme.py" apply >/dev/null 2>&1 || true

# Bluetooth.
sudo systemctl enable --now bluetooth.service 2>/dev/null || true

# Red: iwd gestiona el WiFi (menú de Walker / impala).
sudo systemctl enable --now iwd.service 2>/dev/null || true

# Polkit: permite al grupo wheel subir/bajar interfaces de systemd-networkd sin
# contraseña (opción "Turn Ethernet off/on" del menú WiFi de Walker).
POLKIT_RULE="$HOME/.config/scripts/50-networkd-wheel.rules"
if [ -f "$POLKIT_RULE" ] && ! sudo cmp -s "$POLKIT_RULE" /etc/polkit-1/rules.d/50-networkd-wheel.rules; then
    echo "🔐 Instalando regla de polkit para networkctl up/down..."
    sudo install -m 644 "$POLKIT_RULE" /etc/polkit-1/rules.d/50-networkd-wheel.rules
fi

# NetworkManager choca con iwd por el control de la interfaz WiFi.
if systemctl is-active --quiet NetworkManager; then
    read -p "NetworkManager está activo y choca con iwd. ¿Desactivarlo? [y/N]: " -n 1 -r
    echo
    if [[ $REPLY =~ ^[Yy]$ ]]; then
        sudo systemctl disable --now NetworkManager
    fi
fi

# IP por DHCP: si no la da systemd-networkd, dhcpcd ni NetworkManager, que la dé iwd.
if ! systemctl is-active --quiet systemd-networkd && ! systemctl is-active --quiet dhcpcd \
   && ! systemctl is-active --quiet NetworkManager \
   && [ ! -f /etc/iwd/main.conf ]; then
    echo "🌐 Activando la configuración de red integrada de iwd (DHCP)..."
    sudo mkdir -p /etc/iwd
    printf '[General]\nEnableNetworkConfiguration=true\n' | sudo tee /etc/iwd/main.conf >/dev/null
    sudo systemctl enable --now systemd-resolved.service 2>/dev/null || true
    sudo systemctl restart iwd.service 2>/dev/null || true
fi

echo ""
echo "=========================================="
echo "  ✅ Instalación completa!"
echo "=========================================="
echo ""
echo "Notas:"
echo "  - gpui-shell (la barra), Elephant, Walker y mako arrancan solos desde ~/.config/hypr/modules/autostart.lua"
echo "  - Reiniciar la barra: ~/.config/scripts/restart-bar.sh · tras cambiar su código:"
echo "      cargo install --path ~/.config/gpui-shell --locked --root ~/.local"
echo "  - Ajusta ~/.config/machine/machine.env (teclado, fuente) y haz: hyprctl reload"
echo "  - Atajos: Mod+Space launcher · Mod+V clipboard · Mod+Shift+Esc power"
echo "            Mod+Shift+N WiFi · Mod+Shift+B Bluetooth · Mod+Shift+S captura"
echo "  - Tema: en Walker busca 'Theme' (Aura o según el fondo) · ~/.config/scripts/theme.py"
echo "  - Apps del launcher: blacklist en ~/.config/elephant/desktopapplications.toml"
echo ""
echo "Ejecuta para recargar shell:"
echo "  source ~/.bashrc  # bash"
echo "  source ~/.config/fish/config.fish  # fish"
echo ""
echo "Comandos dotfiles:"
echo "  dot status   # ver estado"
echo "  dot add      # agregar archivos"
echo "  dot commit   # guardar cambios"
echo "  dot push     # subir cambios"
echo ""
