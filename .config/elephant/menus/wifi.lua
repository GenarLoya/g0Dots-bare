-- Menú de WiFi (iwd) para Walker: walker -m menus:wifi
-- Los datos y acciones vienen de ~/.config/scripts/wifi.py (D-Bus de iwd).

Name = "wifi"
NamePretty = "WiFi"
Icon = "󰤨"
Cache = false -- se vuelve a leer cada vez que se abre
FixedOrder = true -- mantener el orden de GetEntries (no alfabético)
Description = "WiFi networks (iwd)"
SearchName = true

local helper = os.getenv("HOME") .. "/.config/scripts/wifi.py"
local ethernet = os.getenv("HOME") .. "/.config/scripts/ethernet.sh"

-- Entrada para apagar/encender el ethernet (systemd-networkd).
local function ethernet_entry()
    local h = io.popen(ethernet .. " status 2>/dev/null")
    local line = h and h:read("*l") or ""
    if h then h:close() end
    local t = {}
    for field in (line .. "\t"):gmatch("([^\t]*)\t") do
        table.insert(t, field)
    end
    local on = t[2] == "1"
    return {
        Text = on and "Turn Ethernet off" or "Turn Ethernet on",
        Subtext = t[1] or "",
        Icon = on and "󰈂" or "󰈀",
        Actions = { toggle = ethernet .. " toggle" },
    }
end

local function run(args)
    local lines = {}
    local h = io.popen(helper .. " " .. args .. " 2>/dev/null")
    if h then
        for line in h:lines() do
            table.insert(lines, line)
        end
        h:close()
    end
    return lines
end

local function split(line)
    local t = {}
    for field in (line .. "\t"):gmatch("([^\t]*)\t") do
        table.insert(t, field)
    end
    return t
end

local function signal_icon(pct)
    -- Iconos de JetBrainsMono Nerd Font (los mismos que el módulo network de Waybar)
    if pct >= 80 then return "󰤨" end
    if pct >= 60 then return "󰤥" end
    if pct >= 40 then return "󰤢" end
    if pct >= 20 then return "󰤟" end
    return "󰤯"
end

function GetEntries()
    local entries = {}
    local status = split(run("status")[1] or "")
    local powered = status[2] == "1"

    if not powered then
        table.insert(entries, {
            Text = "Turn WiFi on",
            Subtext = status[1] or "",
            Icon = "󰤨",
            Actions = { toggle = helper .. " toggle" },
        })
        table.insert(entries, ethernet_entry())
        return entries
    end

    for _, line in ipairs(run("list")) do
        local f = split(line)
        local path, ssid, sec, pct = f[1], f[2], f[3], tonumber(f[4]) or 0
        local connected, known = f[5] == "1", f[6] == "1"

        local state = connected and "Connected" or (known and "Saved" or "New")
        local entry = {
            Text = ssid,
            Subtext = state .. " · " .. pct .. "% · " .. sec,
            Value = path,
            Icon = signal_icon(pct),
        }
        -- Enter: connect/disconnect · Ctrl+D: forget (redes guardadas).
        -- Las teclas se asignan en ~/.config/walker/config.toml ("menus:wifi").
        if connected then
            entry.Actions = { disconnect = helper .. " disconnect" }
        elseif known or sec == "open" then
            -- Sin contraseña: el menú sigue abierto y se refresca.
            entry.Actions = { connect = helper .. " connect '%VALUE%'" }
        else
            -- Pide contraseña: Walker se cierra y wifi.py reabre el menú.
            entry.Actions = { connect_new = helper .. " connect '%VALUE%'" }
        end
        if known then
            entry.Actions.forget = helper .. " forget '%VALUE%'"
        end
        table.insert(entries, entry)
    end

    table.insert(entries, {
        Text = "Scan networks",
        Subtext = "Rescan (reopen the menu to see the results)",
        Icon = "󰑐",
        Actions = { scan = helper .. " scan" },
    })
    table.insert(entries, {
        Text = "Turn WiFi off",
        Subtext = status[1] or "",
        Icon = "󰤮",
        Actions = { toggle = helper .. " toggle" },
    })
    table.insert(entries, ethernet_entry())

    return entries
end
