// Covers the output with one triangle. v0.xy: coordinates in textures that were drawn, v0.zw: 0..1 to the right and up.
void shade() {
    vec2 corner = vec2(float((vertex_number & 1) * 4 - 1), float((vertex_number >> 1) * 4 - 1));
    position = vec4(corner, 0.0, 1.0);
    v0 = vec4(target_uv(corner), 0.5 + 0.5 * corner);
}
