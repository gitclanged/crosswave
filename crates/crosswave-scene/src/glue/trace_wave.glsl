// The form of the sound. Texture `trace`: heights for three voices in x, z and w, of which `heard` gives the shares. Columns
// go across the screen, rows from the present into the past. `at` runs from 0 to 1 in both. Returns the height and its
// slopes along both. With `open`, from 0 to 1, the ribbon opens into three threads with a veil between them: bass from x at
// the bottom, middle notes from z, and high notes from w at the top.
vec4 sound(vec2 at, vec3 heard, float open) {
    if (open != 0.0) {
        float middle = smoothstep(0.22, 0.42, at.y);
        float top = smoothstep(0.58, 0.78, at.y);
        heard = mix(heard, vec3(1.0 - middle, middle - top, top), open);
    }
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
            float height = dot(FETCH(trace, min(max(int(first.x) + j - 1, 0), 127), y).xzw, heard);
            sum += height * vec3(along[j] * across[i], along_slope[j] * across[i], along[j] * across_slope[i]);
        }
    }
    return vec4(sum.x, sum.yz * size, 0.0);
}

