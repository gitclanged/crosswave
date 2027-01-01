// The user's own colours instead of the month's. fu[0]: top, fu[1]: bottom, as they should appear on the screen.
// fu[2].xy: exposure and inverse squared white level, whose tone curve is undone here.
void shade() {
    vec3 shown = mix(fu[1].xyz, fu[0].xyz, v0.w);
#ifdef MUSIC_COLOURS
    shown = music_colour(shown, v0.zw);
#endif
    vec3 dark = 1.0 - shown;
    float white = fu[2].y;
    vec3 exposed = (sqrt(dark * dark + 4.0 * white * shown) - dark) / (2.0 * white);
    color = vec4(exposed / fu[2].x * (127.0 / 128.0) + 0.0625, 1.0);
}
