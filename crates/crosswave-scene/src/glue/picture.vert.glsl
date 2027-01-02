// Like full.vert.glsl, for an output that may be rotated. vu[0]: the matrix from the upright picture to the output.
void shade() {
    vec2 corner = vec2(float((vertex_number & 1) * 4 - 1), float((vertex_number >> 1) * 4 - 1));
    // The opposite of a rotation is the same matrix with rows and columns exchanged.
    vec2 desk = vu[1].xy * corner + vu[1].zw;
    vec2 upright = vec2(dot(vu[0].xz, desk), dot(vu[0].yw, desk));
    position = vec4(corner, 0.0, 1.0);
    v0 = vec4(target_uv(upright), 0.5 + 0.5 * upright);
}
