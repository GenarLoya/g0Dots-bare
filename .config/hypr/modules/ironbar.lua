-- Ironbar - layer rules
-- Blur detrás de la barra (layer-shell). El fondo de la barra es semitransparente
-- (ver ~/.config/ironbar/style.css); ignore_alpha evita difuminar las zonas vacías.

hl.layer_rule({
    match = { namespace = "ironbar" },
    name = "ironbar-blur",
    blur = true,
    ignore_alpha = 0.2,
})
