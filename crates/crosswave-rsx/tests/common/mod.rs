pub mod asm;
use crosswave_rsx::*;
pub fn synthetic() -> Vec<(String, CgProgram)> {
    asm::cases()
        .into_iter()
        .map(|(n, b)| {
            let p = CgProgram::parse(&b).unwrap_or_else(|e| panic!("{n}: {e}"));
            (n, p)
        })
        .collect()
}
use std::path::Path;
pub const INPUT: [&str; 16] = [
    "wpos",
    "col0",
    "col1",
    "fogc",
    "tex0",
    "tex1",
    "tex2",
    "tex3",
    "tex4",
    "tex5",
    "tex6",
    "tex7",
    "tex8",
    "tex9",
    "reserved14",
    "facing",
];
pub const OUTPUT: [&str; 16] = [
    "hpos", "col0", "col1", "bcol0", "bcol1", "fog", "psz", "tex0", "tex1", "tex2", "tex3", "tex4", "tex5", "tex6",
    "tex7", "tex8",
];
pub fn programs() -> Vec<(String, CgProgram)> {
    fn visit(root: &Path, path: &Path, result: &mut Vec<(String, CgProgram)>) {
        for entry in path.read_dir().unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, result)
            } else if matches!(path.extension().and_then(|s| s.to_str()), Some("fpo" | "vpo")) {
                let p = CgProgram::parse(&std::fs::read(&path).unwrap()).unwrap_or_else(|e| panic!("{path:?}: {e}"));
                result.push((path.strip_prefix(root).unwrap().display().to_string(), p))
            }
        }
    }
    let Some(root) = std::env::var_os("CROSSWAVE_LINES_DIR") else {
        eprintln!("skipping private shaders: CROSSWAVE_LINES_DIR unset");
        return Vec::new();
    };
    let root = Path::new(&root);
    let mut all = Vec::new();
    visit(root, root, &mut all);
    assert!(!all.is_empty(), "no shader files under {root:?}");
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}
