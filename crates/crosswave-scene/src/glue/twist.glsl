// In clip space depth and camera distance differ by an almost constant offset.
// Roll the strands about a line through the cloth, keeping the near plane where it was.
// The derivatives are in the same spline spans as the two tangents in cloth().
void twist(vec4 shape, vec4 phase, vec2 whole, inout vec4 p, inout vec3 along, inout vec3 across) {
    float x = 1.5 - 3.0 * whole.y;
    float bend = 2.73 * x + phase.z;
    float bow = sin(bend);
    float slope = 2.73 * cos(bend);
    float angle = shape.y * x + phase.x + 0.74 * bow;
    float speed = shape.y + 0.74 * slope;
    float crest = 6.97 * x + phase.y + 0.97 * bow;
    float low = 3.36 * x + phase.w;
    float axis = shape.w * (sin(crest) + 0.61 * sin(low));
    float rise = shape.w * (cos(crest) * (6.97 + 0.97 * slope) + 0.61 * 3.36 * cos(low));
    float c = cos(angle);
    float s = sin(angle);
    vec2 r = vec2(c, s);
    vec2 d = vec2(-s, c);
    float up = 0.44 * (p.y + 0.84);
    float depth = 0.44 * (p.w - 8.4) + 8.4 * shape.z * (whole.x - 0.5);
    vec2 turned = up * vec2(c, -s) + depth * vec2(s, c);
    vec3 next = vec3(8.4 * x, 8.4 * (axis - 0.059) + turned.x, 8.4 + turned.y);
    vec3 weight = shape.x * vec3(0.64, 1.0, 1.0);
    vec3 change = weight * (next - p.xyw);
    p += change.xyzz;
    // Keep both ends beyond the sides even when a strand turns away from the eye.
    float edge = 6.0 * min(1.0, 6.0 * shape.x);
    float end = max(abs(x) - 0.9, 0.0);
    p.x += edge * x * end * end;
    // The long tangent also sees the changing angle and height along the axis.
    vec2 a = 0.44 * along.yz;
    vec2 b = 0.44 * across.yz + vec2(0.0, 8.4 * shape.z * (8.0 / 127.0));
    vec3 path = vec3(8.4, 8.4 * rise + speed * turned.y, -speed * turned.x);
    along = mix(along, vec3(0.0, dot(r, a), dot(d, a)) - (24.0 / 127.0) * path, weight);
    along.x -= (24.0 / 127.0) * edge * end * (end + 2.0 * abs(x));
    across = mix(across, vec3(0.0, dot(r, b), dot(d, b)), weight);
}
