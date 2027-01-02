// v0.xy: coordinates in the month pictures, whose first row belongs at the bottom. v0.z: 0..1 upwards.
// Keep the whole screen in v0.wy for the music colors. Only the month's picture loses its sides.
void shade() {
    vec2 corner = vec2(float((vertex_number & 1) * 4 - 1), float((vertex_number >> 1) * 4 - 1));
    vec2 place = 0.5 + 0.5 * corner;
    position = vec4(corner, 0.0, 1.0);
    v0 = vec4(0.5 + 0.5 * corner.x * vu[0].x, place.y, place.y, place.x);
}
