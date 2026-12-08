-- Ironbar - layer rules
-- Blur detrás de la barra (layer-shell). La ventana de la barra es transparente y
-- solo las píldoras tienen fondo (semitransparente, ver ~/.config/ironbar/style.css):
-- ignore_alpha hace que solo se difumine lo que hay detrás de ellas.

hl.layer_rule({
    match = { namespace = "ironbar" },
    name = "ironbar-blur",
    blur = true,
    ignore_alpha = 0.2,
})
