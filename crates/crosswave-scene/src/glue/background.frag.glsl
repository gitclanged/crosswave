// fu[0..2]: colour matrix, fu[3], fu[4]: colours that multiply the picture at the top and the bottom.
void shade() {
    vec3 light = max(fp(received()).col0.xyz * mix(fu[4].xyz, fu[3].xyz, v0.z), 0.0);
    color = vec4(max(vec3(dot(fu[0].xyz, light), dot(fu[1].xyz, light), dot(fu[2].xyz, light)), 0.0), 1.0);
#ifdef MUSIC_COLOURS
    // Work between the tone curve of the picture and its inverse, as for a custom gradient.
    vec4 tone = fu[MUSIC_COLOURS];
    vec3 exposed = max(color.xyz - 0.0625, 0.0) * (128.0 / 127.0) * tone.x;
    vec3 shown = music_colour(exposed * (1.0 + exposed * tone.y) / (1.0 + exposed), v0.xy);
    vec3 dark = 1.0 - shown;
    vec3 turned = (sqrt(dark * dark + 4.0 * tone.y * shown) - dark) / (2.0 * tone.y);
    // The wave still sees light below the first entry of the curve. Leave that black level alone in silence.
    vec3 black = mix(min(color.xyz, 0.0625), vec3(0.0625, 0.0625, 0.0625), fu[MUSIC_COLOURS + 1].w);
    // fu[3].w is this month's share when the clock jumps.
    color.xyz = (turned / tone.x * (127.0 / 128.0) + black) * fu[3].w;
#endif
}
