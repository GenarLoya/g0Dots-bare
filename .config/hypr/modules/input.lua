-------------
---- INPUT ----
---------------

local machine = require("modules.machine")

hl.config({
    input = {
        -- Valores por máquina: ~/.config/machine/machine.env
        kb_layout  = machine.get("KB_LAYOUT", "us"),
        kb_variant = machine.get("KB_VARIANT", ""),
        kb_model   = "",
        kb_options = machine.get("KB_OPTIONS", ""),
        kb_rules   = "",
        follow_mouse = 1,
        sensitivity = 0,

        touchpad = {
            natural_scroll = false,
        },
    },
})

-- Touchpad gestures
hl.gesture({
    fingers = 3,
    direction = "horizontal",
    action = "workspace"
})

-- Per-device configuration example
-- https://wiki.hypr.land/Configuring/Advanced-and-Cool/Devices/
-- hl.device({
--     name        = "epic-mouse-v1",
--     sensitivity = -0.1,
-- })
