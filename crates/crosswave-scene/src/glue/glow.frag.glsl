// Adds the levels up. fu[level].x: weight.
void shade() {
    vec3 sum = vec3(0.0, 0.0, 0.0);
    for (int level = 0; level < 6; level++) {
        vec2 size = vec2(float(128 >> level), float(64 >> level));
        vec2 place = v0.xy * size;
        vec2 inside = clamp(place, vec2(0.5, 0.5), size - 0.5);
        inside.x += float(level_start(level));
        vec3 glare = SAMPLE_LOD(levels, inside / vec2(256.0, 64.0), 0.0).xyz;
        sum += fu[level].x * towards_border(glare, place, size);
    }
    color = vec4(sum, 1.0);
}
