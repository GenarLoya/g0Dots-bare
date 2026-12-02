-- Configuración por máquina.
-- Lee ~/.config/machine/machine.env (no versionado) y cae a los valores por
-- defecto de machine.env.example si no existe. Uso:
--   local machine = require("modules.machine")
--   machine.get("KB_LAYOUT", "us")

local base = os.getenv("HOME") .. "/.config/machine/"

local function parse(path)
    local vars = {}
    local f = io.open(path, "r")
    if not f then return nil end
    for line in f:lines() do
        local key, value = line:match("^%s*([%w_]+)=(.-)%s*$")
        if key then
            value = value:gsub('^"(.*)"$', "%1"):gsub("^'(.*)'$", "%1")
            vars[key] = value
        end
    end
    f:close()
    return vars
end

local vars = parse(base .. "machine.env") or parse(base .. "machine.env.example") or {}

-- Regenera los archivos derivados (Ghostty, etc.) en cada carga/recarga.
os.execute(base .. "sync.sh")

local M = { vars = vars }

function M.get(key, default)
    local v = vars[key]
    if v == nil or v == "" then return default end
    return v
end

return M
