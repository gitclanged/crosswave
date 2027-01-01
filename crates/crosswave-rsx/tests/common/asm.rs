//! Tiny test assembler. All words are built from fields here.
pub type Slot = [u32; 4];
pub fn word(buf: &mut [u8], offset: usize, value: u32) {
    buf[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}
pub fn binary(fp: bool, slots: &[Slot], param: Option<(u32, u32, u32)>) -> Vec<u8> {
    let mut data = vec![0; 160 + slots.len() * 16];
    let bytes = data.len() as u32;
    for (i, v) in [
        if fp { 7004 } else { 7003 },
        6,
        bytes,
        u32::from(param.is_some()),
        64,
        32,
        bytes - 160,
        160,
        (bytes - 160) / 16,
    ]
    .into_iter()
    .enumerate()
    {
        word(&mut data, i * 4, v)
    }
    if let Some((ty, res, reg)) = param {
        for (i, v) in [ty, res, 4102, reg, 112, 0, 0, 0, 4097, 0, 1, 0].into_iter().enumerate() {
            word(&mut data, 64 + i * 4, v)
        }
        data[112..117].copy_from_slice(b"gain\0");
    }
    for (i, slot) in slots.iter().enumerate() {
        for (j, &v) in slot.iter().enumerate() {
            word(&mut data, 160 + i * 16 + j * 4, if fp { v.rotate_left(16) } else { v })
        }
    }
    data
}
pub const ID: u32 = 0b11_10_01_00;
pub const R: u32 = ID << 9;
pub const V: u32 = R | 1;
pub fn fp(op: u32, mask: u32, src: u32) -> Slot {
    [op << 24 | mask << 9, src | 7 << 18 | ID << 21, R, R]
}
pub fn flow(op: u32, cond: u32, other: u32, end: u32) -> Slot {
    [(op - 64) << 24 | 1 << 30, cond << 18 | ID << 21, (1 << 31) | (other * 4), end * 4]
}
pub fn vp(vec: u32, scalar: u32, src: [u32; 3], out: u32) -> Slot {
    let [x, y, z] = src;
    [
        7 << 10 | 0b00_01_10_11 << 2 | 63 << 15 | 1 << 30,
        vec << 22 | scalar << 27 | x >> 9,
        x << 23 | y << 6 | z >> 11,
        z << 21 | 15 << 13 | 63 << 7 | out << 2,
    ]
}
pub const ATTR: u32 = 0b00_01_10_11 << 8 | 2;
pub fn cases() -> Vec<(String, Vec<u8>)> {
    let mut result = Vec::new();
    let mut add = |name: &str, mut code: Vec<Slot>, param| {
        let fragment = name.ends_with("fpo");
        code.last_mut().unwrap()[if fragment { 0 } else { 3 }] |= 1;
        result.push((name.to_string(), binary(fragment, &code, param)))
    };
    let mut flags = fp(1, 5, V);
    flags[0] |= 1 << 30 | 1 << 8;
    let mut pred = fp(32, 15, V);
    pred[1] &= !(3 << 18); // GT
    add("masked.fpo", vec![flags, pred], None);
    let mut r = fp(1, 15, V);
    r[0] |= 1 << 1;
    let mut half = fp(1, 5, V);
    half[0] |= 1 << 7;
    add("alias.fpo", vec![fp(1, 15, V), half, fp(1, 15, R | 256)], None);
    let plus = fp(3, 15, V);
    add("repeat.fpo", vec![flow(68, 7, 3, 2), plus, flow(67, 7, 2, 5), plus, flow(64, 7, 0, 0), fp(1, 15, R)], None);
    add("if.fpo", vec![flags, flow(66, 4, 3, 4), fp(1, 15, V), fp(32, 15, V), fp(1, 15, R)], None);
    add("nested.fpo", vec![flow(68, 7, 3, 4), plus, flow(66, 0, 4, 4), fp(33, 15, V), fp(1, 15, R)], None);
    add("call.fpo", vec![flow(65, 7, 0, 2), flow(69, 7, 0, 0), fp(1, 15, V), flow(69, 7, 0, 0)], None);
    let mut kill = fp(18, 0, R);
    kill[1] &= !(6 << 18);
    add("kill.fpo", vec![flags, kill, fp(1, 15, V)], None);
    for (pack, unpack) in [(19, 20), (36, 37), (39, 40), (41, 42)] {
        add(&format!("pack{pack}.fpo"), vec![fp(pack, 15, V), fp(unpack, 15, R)], None)
    }
    for (name, op) in [("dp2a", 46), ("lrp", 31), ("nrm", 57), ("lit", 30), ("divsq", 59), ("pow", 38)] {
        let mut alu = fp(op, 15, V);
        alu[2] = R | 4;
        alu[3] = R | 4;
        add(&format!("{name}.fpo"), vec![r, alu], None)
    }
    for (name, op) in [("project", 24), ("grad", 25), ("level", 47), ("bias", 49)] {
        let mut tex = fp(op, 15, V);
        tex[2] = V;
        tex[3] = V;
        add(&format!("{name}.fpo"), vec![tex], Some((1066, 2048, 0)))
    }
    for (name, ty) in [("line", 1065), ("cube", 1069)] {
        add(&format!("{name}.fpo"), vec![fp(23, 15, V)], Some((ty, 2048, 0)));
    }
    let a = [ATTR; 3];
    add("fetch.vpo", vec![vp(25, 0, a, 0)], Some((1066, 2048, 0)));
    let mut arl = vp(13, 0, a, 31);
    arl[0] &= !(63 << 15);
    let mut indirect = vp(1, 0, [ATTR | 1, ATTR, ATTR], 0);
    indirect[3] |= 2;
    add("indexed.vpo", vec![arl, indirect], Some((1048, 2178, 0)));
    let mut branch = vp(0, 9, a, 31);
    branch[2] &= !63;
    branch[3] = (branch[3] & !(7 << 29)) | 2 << 29;
    add("branch.vpo", vec![branch, vp(1, 0, a, 0), vp(1, 0, a, 1)], None);
    for (op, name) in [(5, "exp"), (6, "log"), (7, "lit")] {
        let mut scalar = vp(0, op, a, 0);
        scalar[0] &= !(1 << 30);
        scalar[3] |= 15 << 17;
        add(&format!("{name}.vpo"), vec![scalar], None);
    }
    // R0.x is partially overwritten through H0.x. H1.zw replaces R0.w.
    // The old R0.yz lanes must still pass through unchanged.
    let mut low = fp(1, 1, V);
    low[0] |= 1 << 7;
    let mut high = fp(1, 12, V);
    high[0] |= 1 << 7 | 1 << 1;
    add("half_to_word.fpo", vec![fp(1, 15, V), low, high], None);
    // A live H0 definition followed by a full replacement of R0.
    let mut reuse = fp(1, 15, V);
    reuse[0] |= 1 << 7;
    add("reuse.fpo", vec![reuse, fp(1, 15, R | 256)], None);
    let mut pred_half = low;
    pred_half[1] &= !(3 << 18);
    add("predicated_alias.fpo", vec![flags, fp(1, 15, V), pred_half], None);
    add("dependent.fpo", vec![reuse, fp(23, 15, R | 256)], Some((1066, 2048, 0)));
    result
}
