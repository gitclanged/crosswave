// Reads beyond the first and last texel of the glare's textures mix with a black border. `place` is in texels, inside the
// texture.
vec3 towards_border(vec3 glare, vec2 place, vec2 size) {
    vec2 share = min(min(place, size - place) + 0.5, 1.0);
    return glare * share.x * share.y;
}
