-- Bluetooth menu for Walker: walker -m menus:bluetooth
-- Data and actions come from ~/.config/scripts/bt.py (BlueZ D-Bus + bluetoothctl).
-- Keys are assigned in ~/.config/walker/config.toml ("menus:bluetooth").

Name = "bluetooth"
NamePretty = "Bluetooth"
Icon = "󰂯"
Cache = false
FixedOrder = true
Description = "Bluetooth devices"
SearchName = true

local helper = os.getenv("HOME") .. "/.config/scripts/bt.py"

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

-- JetBrainsMono Nerd Font glyphs by BlueZ device icon
local icons = {
    ["audio-headset"] = "󰋋",
    ["audio-headphones"] = "󰋋",
    ["audio-card"] = "󰓃",
    ["input-keyboard"] = "󰌌",
    ["input-mouse"] = "󰍽",
    ["input-gaming"] = "󰊴",
    ["phone"] = "󰏲",
    ["computer"] = "󰟀",
}

function GetEntries()
    local entries = {}
    local status = split(run("status")[1] or "")

    if status[2] ~= "1" then
        table.insert(entries, {
            Text = "Turn Bluetooth on",
            Subtext = status[1] or "",
            Icon = "󰂯",
            Actions = { toggle = helper .. " toggle" },
        })
        return entries
    end

    for _, line in ipairs(run("list")) do
        local f = split(line)
        local mac, name, icon = f[1], f[2], f[3]
        local paired, connected = f[4] == "1", f[5] == "1"

        local state = connected and "Connected" or (paired and "Paired" or "New")
        local entry = {
            Text = name,
            Subtext = state .. " · " .. mac,
            Value = mac,
            Icon = connected and "󰂱" or (icons[icon] or "󰂯"),
        }
        if connected then
            entry.Actions = { disconnect = helper .. " disconnect '%VALUE%'" }
        else
            entry.Actions = { connect = helper .. " connect '%VALUE%'" }
        end
        if paired then
            entry.Actions.forget = helper .. " forget '%VALUE%'"
        end
        table.insert(entries, entry)
    end

    table.insert(entries, {
        Text = "Scan for devices",
        Subtext = status[3] == "1" and "Scanning… reopen the menu to see new devices" or "Search for nearby devices (15 s)",
        Icon = "󰑐",
        Actions = { scan = helper .. " scan" },
    })
    table.insert(entries, {
        Text = "Turn Bluetooth off",
        Subtext = status[1] or "",
        Icon = "󰂲",
        Actions = { toggle = helper .. " toggle" },
    })

    return entries
end
