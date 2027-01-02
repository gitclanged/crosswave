//! Build the native libraries first. Gradle packages only the ABIs built in this run.
use crate::{Result, dist, private_paths, root, run, target_dir};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const ARM: &str = "aarch64-linux-android";
const X86: &str = "x86_64-linux-android";
const LIB: &str = "libcrosswave_android.so";

pub fn build() -> Result {
    let sdk = env::var_os("ANDROID_HOME")
        .or_else(|| env::var_os("ANDROID_SDK_ROOT"))
        .map(PathBuf::from)
        .or_else(|| env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("Android/Sdk")))
        .ok_or("Set ANDROID_HOME to the Android SDK")?;
    let clang = clang(&sdk)?;
    let project = root().join("apps/android");
    // The name of the finished file comes from Cargo, and what Android shows comes from Gradle.
    let version = format!("versionName = \"{}\"", env!("CARGO_PKG_VERSION"));
    if !fs::read_to_string(project.join("app/build.gradle.kts"))?.contains(&version) {
        return Err(format!("app/build.gradle.kts needs {version}, like Cargo.toml").into());
    }
    let libs = project.join("app/src/main/jniLibs");
    let mut abis = Vec::new();
    for (target, abi) in [(ARM, "arm64-v8a"), (X86, "x86_64")] {
        if !installed(target)? {
            if target == ARM {
                return Err(format!("Rust target {target} is not installed").into());
            }
            eprintln!("Skipping {abi} because {target} is not installed.");
            continue;
        }
        // Drive clang directly. On Windows the .cmd wrappers can truncate long linker lines.
        let linker = format!("CARGO_TARGET_{}_LINKER", target.replace('-', "_").to_uppercase());
        let flags =
            format!("-Clink-arg=--target={target}29\x1f-Clink-arg=-Wl,-z,max-page-size=16384{}", private_paths());
        run(Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .args(["build", "--offline", "--release", "-j", "4", "-p", "crosswave-android", "--target", target])
            .env(linker, &clang)
            .env("CARGO_ENCODED_RUSTFLAGS", flags)
            .env("CARGO_PROFILE_RELEASE_PANIC", "unwind"))?;
        let folder = libs.join(abi);
        fs::create_dir_all(&folder)?;
        fs::copy(target_dir().join(target).join("release").join(LIB), folder.join(LIB))?;
        abis.push(abi);
    }
    let wrapper = project.join(if cfg!(windows) { "gradlew.bat" } else { "gradlew" });
    let mut gradle = if cfg!(windows) {
        Command::new(wrapper)
    } else {
        let mut command = Command::new("sh");
        command.arg(wrapper);
        command
    };
    // Package directly so an offline build does not require the separately cached lint tool.
    let status = gradle
        .current_dir(&project)
        .env("ANDROID_HOME", sdk)
        .args(["--offline", "--no-daemon", ":app:packageRelease"])
        .arg(format!("-PcrosswaveAbis={}", abis.join(",")))
        .status()?;
    if !status.success() {
        return Err(format!("Gradle failed ({status})").into());
    }
    let apk = dist::folder()?.join(dist::ANDROID);
    fs::copy(project.join("app/build/outputs/apk/release/app-release.apk"), &apk)?;
    eprintln!("Built {}", apk.display());
    Ok(())
}

fn installed(target: &str) -> Result<bool> {
    let output = Command::new("rustc").args(["--print", "target-libdir", "--target", target]).output()?;
    if !output.status.success() {
        return Err(format!("Cannot locate the Rust library for {target}").into());
    }
    let path = String::from_utf8(output.stdout)?;
    let path = Path::new(path.trim());
    Ok(path.is_dir() && fs::read_dir(path)?.flatten().any(|f| f.file_name().to_string_lossy().starts_with("libstd-")))
}

fn clang(sdk: &Path) -> Result<PathBuf> {
    let host = match env::consts::OS {
        "windows" => "windows-x86_64/bin/clang.exe",
        "macos" => "darwin-x86_64/bin/clang",
        _ => "linux-x86_64/bin/clang",
    };
    let compiler = |ndk: PathBuf| ndk.join("toolchains/llvm/prebuilt").join(host);
    if let Some(path) = env::var_os("ANDROID_NDK_HOME").or_else(|| env::var_os("ANDROID_NDK_ROOT")) {
        let path = compiler(path.into());
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!("Android NDK compiler missing at {}", path.display()).into());
    }
    fs::read_dir(sdk.join("ndk"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| (entry.file_name(), compiler(entry.path())))
        .filter(|(_, path)| path.is_file())
        .max_by_key(|(version, _)| {
            version.to_string_lossy().split('.').filter_map(|v| v.parse::<u32>().ok()).collect::<Vec<_>>()
        })
        .map(|(_, path)| path)
        .ok_or_else(|| "Android NDK missing. Set ANDROID_NDK_HOME to an installed NDK.".into())
}
