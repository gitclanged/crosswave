// Shrinks and blurs along columns. fu[i]: weight of the texels at distance i, per colour.
void shade() {
    ivec2 pixel = ivec2(frag_coord.xy);
    int level = level_at(pixel.x);
    vec3 sum = vec3(0.0, 0.0, 0.0);
    if (level < 6 && pixel.y < (64 >> level)) {
        int last = (64 >> level) - 1;
        int pairs = max((1 << level) >> 1, 1);
        float middle = level == 0 ? 0.5 : 1.0;
        for (int i = -3; i <= 3; i++) {
            int at = pixel.y + i;
            int start = clamp(at, 0, last) << level;
            // The console's reads beyond the edge are half border, which is black.
            float inside = at == clamp(at, 0, last) ? 1.0 : 0.5;
            vec3 mean = vec3(0.0, 0.0, 0.0);
            for (int k = 0; k < pairs; k++) {
                vec2 place = vec2(float(pixel.x) + 0.5, float(start + 2 * k) + middle) / vec2(256.0, 64.0);
                mean += SAMPLE_LOD(rows, place, 0.0).xyz;
            }
            sum += mean * inside * fu[abs(i)].xyz / float(pairs);
        }
    }
    color = vec4(sum, 1.0);
}
