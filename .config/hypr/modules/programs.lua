-- Programs configuration
-- Set programs that you use

local terminal    = "ghostty"
local fileManager = "nautilus"
local launcher    = "walker"
local clipboard   = "walker -m clipboard"
local powermenu   = "walker -m menus:power"

-- Walker (frontend) + Elephant (backend): launcher, clipboard y menús.
-- Los menús propios están en ~/.config/elephant/menus/.

return {
    terminal    = terminal,
    fileManager = fileManager,
    clipboard   = clipboard,
    launcher    = launcher,
    powermenu   = powermenu,
}
