// One quad per sparkle. Texture `dust`: three texels each, for position with opacity, rotation, and velocity with size.
// A row holds 64 sparkles. The size is negative for those that do not bounce. vu[0], vu[1].xy: placement on the screen.
// vu[1].zw: the slope and bow of the whole ribbon. vu[2].x: time since the sparkles last moved.
// vu[2].y: how far they bounce with sound. vu[2].zw undo the difference in scale at the corners.
void shade() {
    int x = (instance_number & 63) * 3;
    int y = instance_number >> 6;
    vec4 inputs[16];
    for (int k = 0; k < 16; k++) {
        inputs[k] = vec4(0.0, 0.0, 0.0, 1.0);
    }
    vec4 motion = FETCH(dust, x + 2, y);
    inputs[0] = FETCH(dust, x, y) + vec4(motion.xyz * vu[2].x, 0.0);
    inputs[11] = FETCH(dust, x + 1, y);
    inputs[8] = vec4(float(vertex_number & 1), float(vertex_number >> 1), 0.0, 1.0);
    vp_out result = vp(inputs);
    send(result);
    vec4 place = result.hpos;
    float size = abs(motion.w);
    bool bounces = vu[2].y != 0.0 && motion.w > 0.0;
    if (size != 1.0 || bounces || vu[2].z != 1.0) {
        // The console knows one size for all, so the corner moves away from the middle here.
        inputs[8].xy = vec2(0.5, 0.5);
        vec4 middle = vp(inputs).hpos;
        place = middle + (place - middle) * size;
        if (vu[2].z != 1.0 && middle.w > 0.0) {
            // Correct the projected offsets, even when the near corners have a different depth.
            vec2 center = middle.xy / middle.w;
            vec2 origin = center * place.w;
            place.xy = origin + (place.xy - origin) * vu[2].zw;
            place.y += swing_at(center.x, vu[1].zw) * place.w;
        }
        if (bounces) {
            // Different ages keep sparkles side by side from moving in step.
            float age = float(instance_number & 7) / 14.0;
            // Far from the ribbon they hardly feel it.
            float near = max(1.0 - abs(middle.y / middle.w), 0.0);
            place.y += vu[2].y * near * near * sound(vec2(0.5 + 0.5 * middle.x / middle.w, age)).x * place.w;
        }
    }
    position = on_screen(place, vu[0], vu[1]);
}
