// A 128 x 128 mesh over the control net. Texture `net`: clip positions, points of a strand in a row.
// vu[0], vu[1]: placement on the screen. vu[2].x: height of the sound's form. vu[2].y: the small folds of sound
// need a finer mesh, which divides each of the console's 127 steps along the ribbon into this many. vu[2].z: distance of the
// threads that bass, middle and high notes have for themselves. vu[4], vu[5]: where the ripples of the last four beats are,
// in widths of the screen from its middle, and how strong each one is. vu[6].xy: the direction in which they count, and
// whether they run from the middle to both ends. vu[6].z: how far one reaches, or 0 without ripples. vu[6].w: how much
// of it parts both sides of the cloth, while the rest lifts the whole cloth. vu[7]: the riff runs along the cloth like a
// rope that is shaken at one end. Its links in the width of the screen, where the first one is, how far the links lift
// the cloth, and how much the melody shines. vu[8].x: how far its notes swing, or 0 if only the melody lifts it. vu[8].yz:
// how much of it still hangs upside down, and the height around which. vu[8].w: how much its notes shine. Then three numbers for each link, newest first: from
// vu[9] the height of the melody, from vu[17] how strong a note swings there, and from vu[25] where in its swing it is.
// All that describes the wave itself. An extra ribbon is a cloth of its own that comes out of the wave and becomes part of it
// again, point by point. vu[33]: height of the sound's form, whether this is such a ribbon, how far it has become part of
// the wave, from 0 to 1, and at which end that begins, 1 for its first column and -1 for its last. vu[34]: its voices, and
// whether its first column belongs to the last one of the wave. vu[35], vu[36].xy: placement of the wave. vu[36].z: whether its
// first row belongs to the last one of the wave. vu[36].w: the extra ribbon's own turn, in radians.
// vu[37], vu[38]: horizontal coordinate before tilt,
// direction of the lift, slope and bow of the ribbon on a tall screen.
// vu[39], vu[40]: amount, pitch, width and height of the twist, then its phases.
float link(int first, int i) {
    int at = clamp(i, 0, 31);
    return vu[first + (at >> 2)][at & 3];
}

vec4 links(int first, int i) {
    return vec4(link(first, i - 1), link(first, i), link(first, i + 1), link(first, i + 2));
}

float ramp(float x) {
    return min(1.0, 10.0 * (0.5 - abs(0.5 - x)));
}

// A point of a cloth in its own frame: where it is, which way it faces, and where it is on the cloth and how it shines.
// `form` and `voice` are like vu[2] and vu[3]. `moves`: whether ripples and riffs run through it.
void cloth(vec4 form, vec4 voice, bool moves, int row, int fine_column, out vec4 place, out vec3 facing, out vec3 looks) {
    int parts = int(form.y);
    int column = fine_column / parts;
    float between = float(fine_column - column * parts) / form.y;
    // The console samples each span at multiples of 16/127, so the last of its eight steps is a little longer.
    vec2 inside = vec2(float(column & 7), float(row & 7)) * (16.0 / 127.0);
    inside.x += between * ((column & 7) == 7 ? 15.0 : 16.0) / 127.0;
    vec4 along = weights(inside.x);
    vec4 along_slope = slopes(inside.x);
    vec4 across = weights(inside.y);
    vec4 across_slope = slopes(inside.y);
    place = vec4(0.0, 0.0, 0.0, 0.0);
    vec3 tangent_along = vec3(0.0, 0.0, 0.0);
    vec3 tangent_across = vec3(0.0, 0.0, 0.0);
    for (int i = 0; i < 4; i++) {
        for (int j = 0; j < 4; j++) {
            vec4 control = FETCH(net, (column >> 3) + j, (row >> 3) + i);
            place += control * (along[j] * across[i]);
            tangent_along += control.xyz * (along_slope[j] * across[i]);
            tangent_across += control.xyz * (along[j] * across_slope[i]);
        }
    }

    vec2 whole = vec2(float(row), float(column) + between) / 127.0;
    if (form.x != 0.0) {
        vec2 across_screen = vec2(0.5 + 0.5 * place.x / place.w, whole.x);
        vec4 height = sound(across_screen, voice.xyz, form.w);
        // The folds of the sound catch the light like the wave's own.
        place.y += form.x * place.w * height.x;
        place.y += form.z * place.w * (smoothstep(0.22, 0.42, whole.x) + smoothstep(0.58, 0.78, whole.x) - 1.0);
        tangent_along.y += form.x * 0.5 * height.y * tangent_along.x;
        tangent_across.y += form.x * (0.5 * height.y * tangent_across.x + place.w * height.z * 8.0 / 127.0);
    }
    float shine = 1.0;
    if (moves && vu[6].z != 0.0) {
        float from_middle = 0.5 * place.x / place.w;
        float way = vu[6].x * from_middle + vu[6].y * sqrt(from_middle * from_middle + 0.002);
        vec4 away = (vec4(way, way, way, way) - vu[4]) / vu[6].z;
        vec4 ripples = max(1.0 - away * away, 0.0);
        float ripple = dot(ripples * ripples * ripples, vu[5]);
        place.y += ripple * place.w * mix(0.045, 0.17 * sin(3.1416 * (whole.x - 0.5)), vu[6].w);
        shine += mix(0.45, 0.6, vu[6].w) * ripple;
    }
    if (moves && vu[7].z != 0.0) {
        float from_middle = 0.5 * place.x / place.w;
        float apart = sqrt(from_middle * from_middle + 0.002);
        float way = (vu[6].x * from_middle + vu[6].y * apart) * vu[7].x + vu[7].y;
        float before = floor(way);
        int i = int(before);
        vec4 near = weights(way - before);
        vec4 change = slopes(way - before);
        float height = dot(links(9, i), near);
        float steep = dot(links(9, i), change);
        // Its first link begins outside the picture, but a small wave shows that place too.
        float begins = vu[6].x == 0.0 ? 1.0 : smoothstep(-0.54, -0.5, vu[6].x * from_middle);
        // The thread of the middle notes plays it. That of the high notes goes along a little, and the bass stays as it is.
        begins *= mix(1.0, smoothstep(0.22, 0.42, whole.x) - 0.6 * smoothstep(0.58, 0.78, whole.x), form.w);
        float note = max(dot(links(17, i), near), 0.0);
        shine += begins * (vu[7].w * abs(height) + vu[8].w * max(1.5 * note - 0.5, 0.0) * note);
        if (vu[8].x != 0.0) {
            float swing = vu[8].x * note;
            float turn = dot(links(25, i), near);
            height += swing * sin(turn);
            steep += swing * cos(turn) * dot(links(25, i), change);
        }
        height *= begins;
        steep *= begins;
        place.y += vu[7].z * height * place.w;
        // Its folds catch the light like the wave's own.
        steep *= vu[7].x * (vu[6].x + vu[6].y * from_middle / apart);
        tangent_along.y += vu[7].z * 0.5 * steep * tangent_along.x;
        tangent_across.y += vu[7].z * 0.5 * steep * tangent_across.x;
    }
    if (vu[39].x != 0.0) {
        vec4 phase = vu[40];
        if (!moves) {
            phase.xy += vu[36].w;
        }
        twist(vu[39], phase, whole, place, tangent_along, tangent_across);
    }
    facing = cross(tangent_across, tangent_along);
    looks = vec3(whole, shine);
}

void shade() {
    int last = 127 * int(vu[2].y);
    int row = vertex_number / (last + 1);
    int fine_column = vertex_number - row * (last + 1);
    bool extra = vu[33].y != 0.0;
    float upside_down = vu[8].y;
    vec4 place = vec4(0.0, 0.0, 0.0, 0.0);
    vec4 seen = vec4(0.0, 0.0, 0.0, 0.0);
    vec3 facing = vec3(0.0, 0.0, 0.0);
    vec3 looks = vec3(0.0, 0.0, 0.0);
    float gone = 0.0;
    // How much of its form this point has from the wave.
    float shape = 1.0;
    // Up to three cloths mix here: an extra ribbon of its own, the wave, and the wave as it hangs upside down. One loop keeps the
    // shader small. With a copy of `cloth` for each, every ribbon cost half as much again, even without a mixture.
    int rounds = extra && vu[33].z == 0.0 ? 1 : upside_down != 0.0 ? 3 : 2;
    LOOP for (int i = extra ? 0 : 1; i < rounds; i++) {
        bool own = i == 0;
        ivec2 at = ivec2(row, fine_column);
        if (!own && extra) {
            at = ivec2(vu[36].z != 0.0 ? 127 - row : row, vu[34].w != 0.0 ? last - fine_column : fine_column);
        }
        // The opposite corner of a cloth that hangs upside down is the nearest one.
        if (i == 2) {
            at = ivec2(127 - at.x, last - at.y);
        }
        vec4 cloth_place;
        vec3 cloth_facing;
        vec3 cloth_looks;
        cloth(own ? vec4(vu[33].x, vu[2].y, 0.0, 0.0) : vu[2], own ? vu[34] : vu[3], !own, at.x, at.y, cloth_place, cloth_facing,
            cloth_looks);
        float share = i == 2 ? shape * upside_down : i == 1 ? shape * (1.0 - upside_down) : 1.0;
        if (own && vu[33].z != 0.0) {
            // One end begins, and the other one follows when that has arrived.
            float from_start = 0.85 * (vu[33].w > 0.0 ? cloth_looks.y : 1.0 - cloth_looks.y) + 0.15 * cloth_looks.x;
            float joined = clamp(1.8 * vu[33].z - 0.8 * from_start, 0.0, 1.0);
            shape = smoothstep(0.0, 0.7, joined);
            share = 1.0 - shape;
            // It lets go of its light only where it already has the form of the wave.
            gone = smoothstep(0.7, 1.0, joined);
        }
        place += share * cloth_place;
        facing += share * cloth_facing;
        looks += share * cloth_looks;
        if (i == 2) {
            cloth_place.xy = vec2(-cloth_place.x, 2.0 * vu[8].z * cloth_place.w - cloth_place.y);
        }
        bool as_wave = extra && !own;
        seen += share * on_screen(cloth_place, as_wave ? vu[35] : vu[0], as_wave ? vu[36] : vu[1]);
    }
    vec4 inputs[16];
    for (int k = 0; k < 16; k++) {
        inputs[k] = vec4(0.0, 0.0, 0.0, 1.0);
    }
    inputs[0] = place;
    inputs[8] = vec4(looks.x, ramp(looks.x) * ramp(looks.y) * looks.z, 0.0, 1.0);
    inputs[9] = vec4(facing, 0.0);
    send(vp(inputs));
    // The console's shader has no use for this number.
    v0.z = gone;
    position = seen;
    // The whole cloth swings together, including a ribbon halfway through joining the wave.
    if (seen.w > 0.0 && (vu[38].x != 0.0 || vu[38].y != 0.0)) {
        float x = dot(vu[37].xy, seen.xy) / seen.w + vu[37].z;
        position.xy += vu[38].xy * (seen.w * swing_at(x, vu[38].zw));
    }
}
