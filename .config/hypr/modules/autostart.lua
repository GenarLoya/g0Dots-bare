--------------------------------
---- AUTOSTART ------
--------------------------------

-- https://wiki.hypr.land/Configuring/Basics/Autostart/
hl.on("hyprland.start", function()
    -- Barra: gpui-shell (~/.config/gpui-shell, binario en ~/.local/bin).
    hl.exec_cmd("~/.local/bin/gpui-shell")
    hl.exec_cmd("~/.config/hypr/scripts/start-graphical-session.sh")
    hl.exec_cmd("awww-daemon")
    -- Notificaciones (WiFi, Bluetooth, etc.)
    hl.exec_cmd("mako")
    -- Modo oscuro para apps GTK/libadwaita (Nautilus, Satty, etc.).
    hl.exec_cmd("gsettings set org.gnome.desktop.interface color-scheme prefer-dark")
    -- Elephant (backend de búsqueda/clipboard) + Walker como servicio (abre al instante).
    hl.exec_cmd("elephant")
    hl.exec_cmd("walker --gapplication-service")
    hl.exec_cmd("sleep 2 && ~/.config/hypr/scripts/random-wallpaper.sh")
end)
