-- Walker - layer rules
-- Blur y sin animación para la ventana de Walker (layer-shell).

hl.layer_rule({
    match = { namespace = "walker" },
    name = "walker-blur",
    blur = true,
    ignore_alpha = 0,
})

hl.layer_rule({
    match = { namespace = "walker" },
    name = "walker-no-anim",
    no_anim = true,
})
