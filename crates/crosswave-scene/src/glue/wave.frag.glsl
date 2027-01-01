// The console's `_Encode` table splits the brightness into a fine and a coarse part, which add up separately.
// fu[0].x: how much of it shows. That table has a darkest step that is not black, so only this can fade a ribbon to nothing.
// v0.z: how much of it has become part of the wave here.
void shade() {
    color = vec4(fp(received()).col0.xy * (fu[0].x * (1.0 - v0.z)), 0.0, 0.0);
}
