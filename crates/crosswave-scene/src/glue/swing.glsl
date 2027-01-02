// The two curves in camera::lift flatten out at the sides, even for sparkles well past the ribbon.
float swing_at(float across, vec2 curve) {
    float x = clamp(across, -1.0, 1.0);
    float square = x * x;
    return curve.x * x * (1.5 - 0.5 * square) + curve.y * (square * (2.0 - square) - 0.5);
}
