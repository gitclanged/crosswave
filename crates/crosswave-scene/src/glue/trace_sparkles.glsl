// The form of the sound. Texture `trace`: heights, for the sparkles in y. Columns go across the screen, rows from the present
// into the past. `at` runs from 0 to 1 in both. Returns the height and its slopes along both.
vec4 sound(vec2 at) {
    vec2 size = vec2(127.0, 15.0);
    vec2 place = clamp(at, vec2(0.0, 0.0), vec2(1.0, 1.0)) * size;
    vec2 first = floor(place);
    vec2 part = place - first;
    vec4 along = weights(part.x);
    vec4 along_slope = slopes(part.x);
    vec4 across = weights(part.y);
    vec4 across_slope = slopes(part.y);
    vec3 sum = vec3(0.0, 0.0, 0.0);
    for (int i = 0; i < 4; i++) {
        int y = min(max(int(first.y) + i - 1, 0), 15);
        for (int j = 0; j < 4; j++) {
            float height = FETCH(trace, min(max(int(first.x) + j - 1, 0), 127), y).y;
            sum += height * vec3(along[j] * across[i], along_slope[j] * across[i], along[j] * across_slope[i]);
        }
    }
    return vec4(sum.x, sum.yz * size, 0.0);
}

