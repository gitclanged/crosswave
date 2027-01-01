// From MUSIC_COLOURS: exposure, inverse squared white level, glare threshold, extra saturation.
// Then direction, from the middle, first link, strength, and 24 hues in turns, newest first. Then how far the colours are
// bent like ink in water, how far they are twisted around the middle, how far they spread from a part of the wave, and where
// the ink has flowed to, from 0 to 2 pi. Then how much of the hues' past the picture shows, how far the colours come from the
// second of two parts of the wave, how dark it is, and how far everything is turned. Then the places of both parts.
// Then the size of the screen, whose shorter side is 1, and how far an album cover has replaced the music's own colours. Then
// five clouds: where each one is, how small, and how far it pushes.
float hue_at(int i) {
    return fu[MUSIC_COLOURS + 2 + (i >> 2)][i & 3];
}

// `place`: 0..1 to the right and up. Returns a place in the ink, whose middle is 0, and how far the clouds turn the hue there.
// The shorter side of the screen is 1.
vec3 flowing(vec2 place) {
    vec4 shape = fu[MUSIC_COLOURS + 8];
    vec2 p = (place - 0.5) * fu[MUSIC_COLOURS + 11].xy;
    float turn = shape.y * (fu[MUSIC_COLOURS + 9].w + 2.5 * exp(-1.1 * dot(p, p)));
    p = vec2(cos(turn) * p.x - sin(turn) * p.y, sin(turn) * p.x + cos(turn) * p.y);
    // Each of these steps bends what the last one has bent, but too little for a fold: folds look like a whirl. Whole multiples
    // of the flow meet again after one round.
    float flow = shape.w;
    p += shape.x * vec2(0.20, 0.15) * sin(vec2(2.3, 1.9) * p.yx + vec2(flow, 2.0 - flow));
    p += shape.x * 0.09 * sin(4.1 * p.yx + vec2(1.0 - 2.0 * flow, 4.0 + flow));
    // The clouds come last. Otherwise everybody could see that they are round.
    vec3 pushed = vec3(p, 0.0);
    for (int i = 0; i < 5; i++) {
        vec4 cloud = fu[MUSIC_COLOURS + 12 + i];
        vec2 away = p - cloud.xy;
        pushed += shape.x * cloud.w * exp(-dot(away, away) * cloud.z) * vec3(away, 0.16);
    }
    return pushed;
}

// How far the colours have to go, from the part of the wave where they start. Round at the start, so that no point shows there.
// `a`, `b`: the ways from both parts.
float from_wave(vec2 a, vec2 b) {
    return 0.62 * mix(sqrt(dot(a, a) + 0.02), sqrt(dot(b, b) + 0.02), fu[MUSIC_COLOURS + 9].y);
}

// How much light is left. The darkness comes from the edges and from between the clouds, like ink too. The last light is where
// the colours start. That way is straight: the ink stretches each movement of the wave, and brightness would show it as a flicker.
float lit(vec2 place, vec2 p) {
    vec4 parts = fu[MUSIC_COLOURS + 10];
    vec2 size = fu[MUSIC_COLOURS + 11].xy;
    float away = from_wave((place - parts.xy) * size, (place - parts.zw) * size) / max(1.0, max(size.x, size.y) / 1.78);
    float flow = fu[MUSIC_COLOURS + 8].w;
    vec2 from_middle = (place - 0.5) * vec2(1.5, 1.25);
    float last = 0.5 + 0.25 * sin(1.9 * p.x - 1.2 * p.y + 2.0 * flow) + 0.25 * sin(2.7 * p.y + 1.4 * p.x - flow);
    last = clamp(0.45 * last + 0.3 * (1.0 - dot(from_middle, from_middle)) + 0.3 * (1.0 - 1.6 * away * away), 0.0, 1.0);
    float level = 1.75 * fu[MUSIC_COLOURS + 9].z - 0.75;
    // At the end of the music it dissolves everywhere at once.
    return mix(1.0, smoothstep(level, level + 0.75, last), fu[MUSIC_COLOURS + 1].w);
}

float travelling_hue(vec2 p, float away) {
    vec4 way = fu[MUSIC_COLOURS + 1];
    vec4 more = fu[MUSIC_COLOURS + 9];
    float x = p.x / fu[MUSIC_COLOURS + 11].x;
    float distance_along = 0.5 + way.x * x + way.y * (sqrt(4.0 * x * x + 0.01) - 0.5);
    distance_along = mix(distance_along, away, fu[MUSIC_COLOURS + 8].z);
    float at = way.z + 20.0 * clamp(more.x * distance_along, 0.0, 1.0);
    int i = clamp(int(at), 1, 21);
    vec4 hues = vec4(hue_at(i - 1), hue_at(i), hue_at(i + 1), hue_at(i + 2));
    return dot(weights(at - float(i)), hues);
}

// Squaring the displayed channels approximates linear light. Equal peaks would turn a dark blue into a bright yellow.
float lightness(vec3 shown) {
    return sqrt(dot(shown * shown, vec3(0.2126, 0.7152, 0.0722)));
}

#ifdef ALBUM_COVER
// The last twelve uniforms lay the cover over the chord circle. As in Cover::ink. The fourth number is the strength.
vec4 cover_ink(float hue) {
    float at = fract(hue) * 12.0;
    int i = min(int(at), 11);
    vec4 share = weights(at - float(i));
    return share.x * fu[MUSIC_COLOURS + 17 + ((i + 11) % 12)] + share.y * fu[MUSIC_COLOURS + 17 + i]
        + share.z * fu[MUSIC_COLOURS + 17 + ((i + 1) % 12)] + share.w * fu[MUSIC_COLOURS + 17 + ((i + 2) % 12)];
}
#endif

vec3 music_colour(vec3 shown, vec2 place) {
    vec3 pushed = flowing(place);
    vec2 p = pushed.xy;
    vec4 parts = fu[MUSIC_COLOURS + 10];
    float away = from_wave(p - flowing(parts.xy).xy, p - flowing(parts.zw).xy);
    float hue = travelling_hue(p, away) + pushed.z;
    shown *= lit(place, p);
    vec3 dye = 0.5 + 0.5 * cos(6.2831853 * (hue - vec3(0.0, 0.3333333, 0.6666667)));
    // Tip the greens towards jade, the yellows towards amber.
    dye.z += 0.72 * dye.y * dye.y * (1.0 - dye.z);
    dye.y *= 1.0 - 0.38 * dye.x;
    float peak = max(shown.x, max(shown.y, shown.z));
    float depth = 1.0 - min(shown.x, min(shown.y, shown.z)) / max(peak, 0.0001);
    float richer = fu[MUSIC_COLOURS].w;
    float saturation = 0.72 + 0.20 * depth + 0.22 * richer;
    dye = max(1.0 + saturation * (dye - 1.0), 0.04);
    float value = lightness(shown);
    dye *= value / lightness(dye);
    // A straight line between the two colours always takes the shorter arc in hue, including across red.
    // Leave some of the differences between the top and bottom, and keep the lightness through the fade.
    vec3 tinted = mix(shown, dye, 0.93 * fu[MUSIC_COLOURS + 1].w);
#ifdef ALBUM_COVER
    vec4 ink = min(1.1 * saturation, 1.0) * cover_ink(hue);
    vec3 art = max(1.0 - ink.xyz, 0.04);
    float most = max(art.x, max(art.y, art.z));
    // As dark as the user's purple, an orange would be brown. A strong colour may be nearly as strong as theirs.
    // Grey between two of them gets two thirds, because it looks brighter than they do at the same strength.
    float same = value / lightness(art);
    float pure = (max(ink.x, max(ink.y, ink.z)) - min(ink.x, min(ink.y, ink.z))) / max(ink.w, 0.0001);
    float strong = peak / most * mix(0.65, 1.0, smoothstep(0.0, 1.0, pure));
    art *= same + 0.8 * ink.w * max(strong - same, 0.0);
    float amount = fu[MUSIC_COLOURS + 11].z;
    tinted = mix(tinted, mix(shown, art, fu[MUSIC_COLOURS + 1].w), amount);
    value = mix(value, lightness(art), fu[MUSIC_COLOURS + 1].w * amount);
#endif
    tinted *= value / max(lightness(tinted), 0.00001);
    // Glare depends on the strongest channel. Keep it near its old peak, even on the blue side of the wheel.
    float top = max(tinted.x, max(tinted.y, tinted.z));
    // A bright grey still needs a little colour even when it is already at the threshold.
    float ceiling = min(1.0, max(fu[MUSIC_COLOURS].z, value + 0.075));
    float limit = max(peak, min(ceiling, (1.48 + 0.2 * richer) * value));
    float keep = min(1.0, max(limit - value, 0.0) / max(top - value, 0.00001));
    return value + keep * (tinted - value);
}
