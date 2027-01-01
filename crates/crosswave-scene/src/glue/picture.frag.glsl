// Background, wave and glow together. fu[3].x: strength of the glow, fu[3].w: of the console's glow, which
// is upside down. fu[3].yz: distance of the four reads below.
// With AFTERGLOW, texture `afterglow` holds the light that the wave has left behind. fu[4], fu[5]: colours of old light on
// the left and on the right. fu[4].w: how much of it all shows, fu[5].w: how much the background colours it. fu[6].xy: how
// strong the shimmer is, and where its colours are. fu[6].zw: cover strength and dip between its hues.
// Each read averages four texels, which together gives the console's filter: 1-2-1 along rows and along columns.
vec4 wave_here() {
    vec2 d = fu[3].yz;
    vec4 sum = SAMPLE_LOD(wave, v0.xy + d, 0.0) + SAMPLE_LOD(wave, v0.xy - d, 0.0);
    sum += SAMPLE_LOD(wave, v0.xy + vec2(d.x, -d.y), 0.0) + SAMPLE_LOD(wave, v0.xy - vec2(d.x, -d.y), 0.0);
    return 0.25 * sum;
}

vec3 glow_at(vec2 place) {
    vec2 size = vec2(128.0, 64.0);
    return towards_border(SAMPLE_LOD(glow, place, 0.0).xyz, place * size, size);
}

void shade() {
    vec3 light = SAMPLE_LOD(background, v0.xy, 0.0).xyz;
    vec3 tint = mix(fu[1].xyz, fu[2].xyz, v0.z);
    float own = wave_light(wave_here());
#ifdef AFTERGLOW
    vec3 old = mix(fu[4].xyz, fu[5].xyz, v0.z);
    if (fu[6].w > 0.0) {
        // Keep the light from both sides, but lose their colour where unrelated hues meet.
        vec3 both = fu[4].xyz + fu[5].xyz;
        old += fu[6].w * min(v0.z, 1.0 - v0.z) * (dot(both, vec3(0.3333333, 0.3333333, 0.3333333)) - both);
    }
    float strongest = max(light.x, max(light.y, light.z));
    // In the dark the background has hardly any colour to give.
    float same = fu[5].w * strongest / (strongest + 0.02);
    old = mix(old, light * (1.4 * max(old.x, max(old.y, old.z)) / max(strongest, 0.0001)), same);
    vec2 left = SAMPLE_LOD(afterglow, v0.xy, 0.0).xy;
    float young = min(left.y, left.x);
    // Only what the wave itself does not outshine.
    float shows = fu[4].w * max(left.x - own, 0.0) / max(left.x, 0.0001);
    light += shows * (0.6 * young * tint + (left.x - young) * old);
    // Thin layers give each thickness a colour of its own, and where the folds are brighter the cloth is thicker.
    vec3 film = 0.5 + 0.5 * cos(6.2832 * (1.8 * sqrt(own) + 0.7 * v0.x + fu[6].y + vec3(0.0, 0.33, 0.67)));
    // Less of pure green and yellow, which look poisonous here.
    film = vec3(0.35, 0.55, 0.5) + vec3(1.3, 0.85, 1.1) * film;
    // With a cover, thickness changes how much of its colour shows through the white light. Another of its colours here could
    // be the opposite one, and both together would be grey.
    if (fu[6].z > 0.0) {
        vec3 ink = tint / max(dot(tint, vec3(0.3333, 0.3333, 0.3333)), 0.0001);
        film = mix(film, 1.0 + (ink - 1.0) * (1.0 + 0.3 * (film.x - 1.0)), fu[6].z);
    }
    tint = mix(tint, dot(tint, vec3(0.3333, 0.3333, 0.3333)) * film, fu[6].x);
#endif
    light += tint * own;
    vec3 shown = min(tone(light) * fu[0].z, 1.0);
    // Each of them is often zero: the first with the user's own colours, the other one unless the user or the music adds to
    // the original.
    if (fu[3].w != 0.0) {
        shown += fu[3].w * glow_at(vec2(v0.x, 1.0 - v0.y));
    }
    if (fu[3].x != 0.0) {
        shown += fu[3].x * glow_at(v0.xy);
    }
    // Breaks up the steps that eight bits would show in soft gradients.
    float noise = fract(52.982918 * fract(dot(frag_coord.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
    color = vec4(shown + noise / 255.0, 1.0);
}
