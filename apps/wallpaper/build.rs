//! Embeds the resources. Shaders are compiled at run time, because they come from the user's firmware file.

#[path = "../resources.rs"]
mod resources;

fn main() {
    resources::embed("crosswave", "Crosswave", "1 24 \"crosswave.manifest\"", "crosswave.manifest".as_ref());
    resources::search_only_system32("crosswave");
    // Only the settings need these, and the wallpaper runs for days without them. The program restricts where Windows
    // looks for them before anything else.
    for library in ["d2d1", "dwrite", "uiautomationcore", "oleaut32", "imm32", "cabinet", "bcrypt"] {
        println!("cargo:rustc-link-arg-bin=crosswave=/DELAYLOAD:{library}.dll");
    }
    println!("cargo:rustc-link-arg-bin=crosswave=delayimp.lib");
    // The tests are linked the same way but use less.
    println!("cargo:rustc-link-arg-bin=crosswave=/IGNORE:4199");
}
