// fu[0]: exposure, inverse squared white level, fade, glare threshold. fu[1], fu[2]: wave colours on the left and right.
float wave_light(vec4 encoded) {
    return encoded.x / 32.0 + encoded.y * 0.5;
}

float curve(float exposed) {
    return exposed * (1.0 + exposed * fu[0].y) / (1.0 + exposed);
}

// The console reads the curve from a table whose first entry stands for a light of 1/16. Anything darker is black.
vec3 tone(vec3 light) {
    vec3 exposed = max(light - 0.0625, 0.0) * (128.0 / 127.0) * fu[0].x;
    return vec3(curve(exposed.x), curve(exposed.y), curve(exposed.z));
}

float glare_strength(float shown) {
    return max(shown, 1.0) * (shown - fu[0].w);
}

vec3 glare_of(vec3 light) {
    vec3 shown = tone(light);
    float strength = glare_strength(max(shown.x, max(shown.y, shown.z)));
    // The console looks the strength up by blue and by the larger of red and green. Between the entries of that table,
    // greys come out a little stronger.
    vec2 entry = max(8.0 * vec2(light.z, max(light.x, light.y)) - 0.5, 0.0);
    float low = floor(entry.x);
    if (low == floor(entry.y)) {
        vec2 ends = vec2(low, low + 1.0) * (16.0 / 127.0) * fu[0].x;
        vec2 part = entry - low;
        float rise = glare_strength(curve(ends.y)) - glare_strength(curve(ends.x));
        strength += rise * min(part.x, part.y) * (1.0 - max(part.x, part.y));
    }
    return min(shown, 1.0) * clamp(strength, 0.0, 8.0);
}
