// One quad per sparkle. Texture `dust`: three texels each, for position with opacity, rotation, and velocity with size.
// A row holds 64 sparkles. The size is negative for those that do not bounce. vu[0], vu[1]: placement on the screen. vu[2].x: time since the sparkles last moved.
// vu[2].y: how far they bounce with sound.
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
    if (size != 1.0 || bounces) {
        // The console knows one size for all, so the corner moves away from the middle here.
        inputs[8].xy = vec2(0.5, 0.5);
        vec4 middle = vp(inputs).hpos;
        place = middle + (place - middle) * size;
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
