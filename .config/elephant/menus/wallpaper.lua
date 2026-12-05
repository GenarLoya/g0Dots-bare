-- Menú de fondos de pantalla para Walker: walker -m menus:wallpaper (Mod+Shift+W)
-- Fondos en ~/.config/hypr/walls; datos y acciones en ~/.config/scripts/wallpaper.sh.

Name = "wallpaper"
NamePretty = "Wallpaper"
Icon = "󰸉"
Cache = false -- se vuelve a leer cada vez que se abre (marca el fondo actual)
FixedOrder = true
Description = "Wallpapers (awww)"
SearchName = true

local helper = os.getenv("HOME") .. "/.config/scripts/wallpaper.sh"

local function split(line)
    local t = {}
    for field in (line .. "\t"):gmatch("([^\t]*)\t") do
        table.insert(t, field)
    end
    return t
end

-- "castlevania-5120x2880-20690.jpg" -> "castlevania 20690"
local function pretty(path)
    local name = path:match("([^/]+)$") or path
    name = name:gsub("%.%w+$", "")
    name = name:gsub("%-%d+x%d+", "")
    name = name:gsub("[-_]+", " ")
    return name
end

function GetEntries()
    local entries = {}

    local h = io.popen(helper .. " list 2>/dev/null")
    if not h then
        return entries
    end
    for line in h:lines() do
        local f = split(line)
        local path, icon, current = f[1], f[2], f[3] == "1"
        if path and path ~= "" then
            table.insert(entries, {
                Text = pretty(path),
                Subtext = current and "Current" or (path:match("([^/]+)$") or ""),
                Value = path,
                Icon = icon ~= "" and icon or "image-x-generic",
                -- Vista previa en vivo: al seleccionarlo se pone en el escritorio; si Walker se
                -- cierra sin Enter/Ctrl+R vuelve el fondo anterior (wallpaper.sh preview/watch).
                Preview = helper .. " preview '" .. path .. "'",
                PreviewType = "command",
                -- Enter: poner este fondo · Ctrl+R: uno al azar (teclas en ~/.config/walker/config.toml)
                Actions = {
                    set = helper .. " set '%VALUE%'",
                    random = helper .. " random",
                },
            })
        end
    end
    h:close()

    return entries
end
