-- Walker - layer rules
-- Blur detrás de la ventana de Walker (layer-shell).
-- La animación de entrada es la global de capas (layersIn en animations.lua).

hl.layer_rule({
    match = { namespace = "walker" },
    name = "walker-blur",
    blur = true,
    ignore_alpha = 0,
})
