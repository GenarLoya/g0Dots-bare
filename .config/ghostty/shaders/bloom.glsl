// Bloom: el texto claro brilla un poco sobre el fondo oscuro.
// Difumina los píxeles claros alrededor de cada punto y los suma encima.

const float RADIUS    = 3.0;  // alcance del brillo, en píxeles
const float STRENGTH  = 0.18; // intensidad del brillo
const float THRESHOLD = 0.25; // luminancia a partir de la cual un píxel brilla
const int   SAMPLES   = 24;

float luma(vec3 c) { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    vec4 base = texture(iChannel0, uv);

    vec3 glow = vec3(0.0);
    float total = 0.0;
    // Espiral dorada: muestras repartidas en un disco, más densas en el centro.
    for (int i = 0; i < SAMPLES; i++) {
        float t = (float(i) + 0.5) / float(SAMPLES);
        float r = sqrt(t) * RADIUS;
        float a = float(i) * 2.39996;
        vec2 off = vec2(cos(a), sin(a)) * r / iResolution.xy;
        vec3 c = texture(iChannel0, uv + off).rgb;
        float w = exp(-t * 2.0);
        glow += c * smoothstep(THRESHOLD, THRESHOLD + 0.35, luma(c)) * w;
        total += w;
    }
    glow /= total;

    fragColor = vec4(base.rgb + glow * STRENGTH, max(base.a, luma(glow) * STRENGTH));
}
