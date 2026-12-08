// Glitch: de vez en cuando, franjas horizontales se desplazan y los colores se separan
// (RGB) durante una fracción de segundo. El resto del tiempo la imagen queda intacta.

const float FREQUENCY = 0.025; // probabilidad de glitch en cada intervalo (0.025 ≈ cada 3-4 s)
const float STEP      = 0.08; // duración de cada intervalo, en segundos
const float SHIFT     = 0.03; // desplazamiento máximo de una franja (fracción del ancho)
const float SPLIT     = 4.0;  // separación RGB máxima, en píxeles
const float BANDS     = 3.0;  // cuántas franjas, como mucho, se mueven a la vez

float hash(float n) { return fract(sin(n * 127.1) * 43758.5453); }

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    float slot = floor(iTime / STEP);
    float on = step(1.0 - FREQUENCY, hash(slot));

    float dx = 0.0;
    float split = 0.0;
    if (on > 0.0) {
        // Franjas: posición y alto aleatorios por intervalo.
        for (float i = 0.0; i < BANDS; i++) {
            float y = hash(slot * 7.3 + i);
            float h = 0.01 + 0.06 * hash(slot * 3.1 + i);
            if (abs(uv.y - y) < h) {
                dx += (hash(slot * 5.7 + i) - 0.5) * 2.0 * SHIFT;
                split = SPLIT * (0.5 + hash(slot * 9.9 + i));
            }
        }
    }

    vec2 o = vec2(split / iResolution.x, 0.0);
    vec2 p = uv + vec2(dx, 0.0);
    vec4 base = texture(iChannel0, p);
    float r = texture(iChannel0, p + o).r;
    float b = texture(iChannel0, p - o).b;
    fragColor = vec4(r, base.g, b, base.a);
}
