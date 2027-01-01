// What is bright enough to glow, averaged over the area of each texel. fu[3].xy: samples per texel,
// fu[3].z: how much of the background's own glow to remove.
void shade() {
    vec3 back = SAMPLE_LOD(background, v0.xy, 0.0).xyz;
    vec3 tint = mix(fu[1].xyz, fu[2].xyz, v0.z);
    vec3 sum = vec3(0.0, 0.0, 0.0);
    vec2 corner = frag_coord.xy - 0.5;
    // Written out, because graphics processors are several times faster when they know the numbers beforehand.
    for (int y = 0; y < 17; y++) {
        for (int x = 0; x < 15; x++) {
            vec2 place = (corner + (vec2(float(x), float(y)) + 0.5) / fu[3].xy) / vec2(128.0, 64.0);
            sum += glare_of(back + tint * wave_light(SAMPLE_LOD(wave, place, 0.0)));
        }
    }
    color = vec4(max(sum / (fu[3].x * fu[3].y) - glare_of(back) * fu[3].z, 0.0), 1.0);
}
