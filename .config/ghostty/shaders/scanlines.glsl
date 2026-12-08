// Scanlines: líneas horizontales finas, como un monitor CRT.

const float PERIOD   = 3.0;  // distancia entre líneas, en píxeles
const float DARKNESS = 0.2;  // cuánto oscurece cada línea (0 = nada, 1 = negro)

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    vec4 base = texture(iChannel0, uv);
    // Onda suave en vez de líneas duras: oscurece en el centro de cada línea.
    float wave = 0.5 + 0.5 * cos(6.28318 * fragCoord.y / PERIOD);
    fragColor = vec4(base.rgb * (1.0 - DARKNESS * wave), base.a);
}
