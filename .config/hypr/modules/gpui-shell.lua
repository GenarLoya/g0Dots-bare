-- gpui-shell - layer rules
-- Blur detrás de la barra GPUI (~/.config/gpui-shell). El fondo es semitransparente;
-- ignore_alpha evita difuminar las zonas vacías.

hl.layer_rule({
    match = { namespace = "gpui-shell" },
    name = "gpui-shell-blur",
    blur = true,
    blur_popups = true, -- tooltips, calendario y panel de control
    ignore_alpha = 0.2,
})
