-- Appearance theme - CachyOS style
-- Managed by dotfiles

-- Border colors: modules/colors.lua lo genera ~/.config/scripts/theme.py (Aura o
-- según el fondo). El borde activo es el mismo acento que el workspace activo de la barra.
-- Si aún no existe, Aura.
-- dofile (no require) para releerlo en cada recarga de la config.
local ok, colors = pcall(dofile, os.getenv("HOME") .. "/.config/hypr/modules/colors.lua")
if not ok or type(colors) ~= "table" then colors = {} end
local active_border = colors.active_border or "#a277ff"
local inactive_border = colors.inactive_border or "#798bb2"

-- General appearance
hl.config({
    general = {
        gaps_in  = 2,
        gaps_out = 7,
        border_size = 1,
        col = {
            active_border   = active_border,
            inactive_border = inactive_border,
        },
        resize_on_border = false,
        allow_tearing   = false,
        layout          = "dwindle",
    },
})

-- Window decoration
hl.config({
    decoration = {
        rounding       = 4,
        rounding_power = 2,
        active_opacity   = 0.95,
        inactive_opacity = 0.85,

        shadow = {
            enabled      = false,
            range        = 4,
            render_power = 3,
            color        = 0xee1a1a1a,
        },

        -- Borde interior: el "inner glow" nativo, corto y con caída rápida para que
        -- parezca una línea. Mismos colores que el borde (acento / inactivo), translúcidos.
        glow = {
            enabled        = true,
            range          = 4,
            render_power   = 4,
            color          = "rgba(" .. active_border:sub(2) .. "99)",
            color_inactive = "rgba(" .. inactive_border:sub(2) .. "44)",
        },

        blur = {
            enabled  = true,
            size     = 5,
            passes   = 4,
            vibrancy = 0.1696,
        },
    },
})

-- Animations
hl.config({
    animations = {
        enabled = true,
    },
})

hl.animation({ leaf = "global", enabled = true, speed = 3, bezier = "quick" })
