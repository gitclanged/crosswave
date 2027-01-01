// Light that the wave has left behind. Texture `before`: the same a moment ago, `wave`: the present. x: light, y: the part
// of it that is still young. fu[0]: seconds since then, what is left of old and of young light, how much the wave leaves.
// fu[1]: middle of the wave, width by height of the picture, time. fu[2]: speed away from the wave and upwards, growth, turn.
// fu[3]: turn of both halves in opposite directions, drift, what fades in any case. fu[4].xy: direction across the wave.
float light_at(vec2 place) {
    return wave_light(SAMPLE_LOD(wave, target_uv(2.0 * place - 1.0), 0.0));
}

void shade() {
    // In heights of the picture, so that circles are round.
    vec2 from = (v0.zw - fu[1].xy) * vec2(fu[1].z, 1.0);
    float seconds = fu[0].x;
    float across = dot(from, fu[4].xy);
    float along = dot(from, vec2(fu[4].y, -fu[4].x));
    float turn = fu[2].w - fu[3].x * along / sqrt(along * along + 0.04);
    vec2 speed = fu[2].z * from + turn * vec2(-from.y, from.x);
    speed += fu[2].x * across / sqrt(across * across + 0.0016) * fu[4].xy;
    speed.y += fu[2].y;
    // Each part depends on the other axis only, which bends the light but never gathers it.
    float time = fu[1].w;
    speed.x += fu[3].y * (sin(5.1 * from.y + 0.37 * time) + 0.6 * sin(11.3 * from.y - 0.53 * time + 1.0));
    speed.y += fu[3].y * (sin(4.3 * from.x - 0.41 * time) + 0.6 * sin(9.7 * from.x + 0.61 * time + 2.0));
    vec2 source = v0.zw - seconds * speed / vec2(fu[1].z, 1.0);
    vec2 old = SAMPLE_LOD(before, target_uv(2.0 * source - 1.0), 0.0).xy * fu[0].yz;
    vec2 inside = step(vec2(0.0, 0.0), source) * step(source, vec2(1.0, 1.0));
    old = max(old * (inside.x * inside.y) - fu[3].z, 0.0);
    // All that the wave has touched on the way, or fast light would leave separate lines behind.
    float light = 0.0;
    UNROLL for (int i = 0; i < 6; i++) {
        light = max(light, light_at(mix(v0.zw, source, float(i) / 6.0)));
    }
    light = max(light - 0.03, 0.0) * fu[0].w;
    color = vec4(max(old, vec2(light, light)), 0.0, 1.0);
}
