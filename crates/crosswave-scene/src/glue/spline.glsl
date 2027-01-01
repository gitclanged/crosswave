// A uniform cubic B-spline: the weights of four neighbours, and how they change.
vec4 weights(float t) {
    float s = 1.0 - t;
    float t2 = t * t;
    return vec4(s * s * s, 4.0 - 6.0 * t2 + 3.0 * t2 * t, 1.0 + 3.0 * (t + t2 - t2 * t), t2 * t) / 6.0;
}

vec4 slopes(float t) {
    float s = 1.0 - t;
    return vec4(-0.5 * s * s, t * (1.5 * t - 2.0), 0.5 + t - 1.5 * t * t, 0.5 * t * t);
}

