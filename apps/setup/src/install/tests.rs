//! Real Windows files, shell links and per-user registry values, all under private test roots.
use super::*;
use crosswave_scene::import;
use std::sync::Mutex;
use windows::{
    Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW},
    core::HSTRING,
};

static TEST_KEY: Mutex<()> = Mutex::new(());

fn isolated(test: impl FnOnce(&mut Plan)) {
    let _lock = TEST_KEY.lock().unwrap_or_else(|p| p.into_inner());
    let name = format!("CrosswaveTest-{}", process::id());
    let root = env::temp_dir().join(&name);
    fs::create_dir(&root).unwrap();
    let prefix = format!(r"Software\{name}");
    let args = [std::ffi::OsString::from("--no-launch")];
    let mut plan = Plan {
        dir: root.join("Install folder"),
        prefix: prefix.clone(),
        shortcut: root.join("Crosswave.lnk"),
        settings: root.join("Settings"),
        options: Options::parse(Path::new("setup.exe"), args).unwrap().unwrap(),
        source: Source::default(),
        startup: true,
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| test(&mut plan)));
    // SAFETY: This process owns the disposable test key. No production prefix is involved.
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(prefix));
    }
    fs::remove_dir_all(root).unwrap();
    if let Err(error) = result {
        std::panic::resume_unwind(error)
    }
}

fn install(plan: &Plan) {
    plan.install(b"app", Some(b"data"), b"setup", &mut |_, _| true).unwrap();
}
fn startup(plan: &Plan) -> bool {
    registry::startup(&plan.prefix)
}
fn registered(plan: &Plan) -> bool {
    registry::read(&format!(r"{}\Uninstall\Crosswave", plan.prefix), "DisplayName").unwrap().is_some()
}
fn verify(plan: &Plan) {
    assert_eq!(fs::read(plan.app()).unwrap(), b"app");
    assert_eq!(fs::read(plan.uninstaller()).unwrap(), b"setup");
    assert_eq!(fs::read(plan.dir.join(FILE_NAME)).unwrap(), b"data");
    assert_eq!(fs::read_dir(&plan.dir).unwrap().count(), 3);
    assert!(shell::points_to(&plan.shortcut, &plan.app()).unwrap());
    assert!(startup(plan) && registered(plan));
}

#[test]
fn install_and_uninstall() {
    isolated(|plan| {
        install(plan);
        verify(plan);
        plan.options.uninstall = true;
        plan.run(&mut |_, _| true).unwrap();
        assert!(!plan.dir.exists() && !plan.shortcut.exists());
        assert!(!startup(plan) && !registered(plan));
    })
}

#[test]
fn cancel_after_publishing_files() {
    isolated(|plan| {
        let error = plan.install(b"app", Some(b"data"), b"setup", &mut |p, _| p < 96).unwrap_err();
        assert_eq!(error.code, 1);
        assert!(!plan.dir.exists() && !plan.shortcut.exists());
        assert!(!startup(plan) && !registered(plan));
    })
}

#[test]
fn cancel_restores_upgrade_and_uninstall() {
    isolated(|plan| {
        install(plan);
        plan.startup = false;
        let error = plan.install(b"new", Some(b"other"), b"changed", &mut |p, _| p < 99).unwrap_err();
        assert_eq!(error.code, 1);
        verify(plan);
        plan.options.uninstall = true;
        assert_eq!(plan.run(&mut |p, _| p < 99).unwrap_err().code, 1);
        verify(plan);
    })
}

#[test]
fn disk_error_rolls_back_published_files() {
    isolated(|plan| {
        install(plan);
        let real = plan.shortcut.clone();
        plan.shortcut = plan.app().join("unwritable.lnk");
        assert_eq!(plan.install(b"new", Some(b"other"), b"changed", &mut |_, _| true).unwrap_err().code, 6);
        plan.shortcut = real;
        verify(plan);
    })
}

#[test]
fn upgrade_replaces_files_and_disables_startup() {
    isolated(|plan| {
        install(plan);
        plan.startup = false;
        fs::create_dir(&plan.settings).unwrap();
        fs::write(plan.settings.join(FILE_NAME), b"old").unwrap();
        plan.install(b"new", Some(b"other"), b"changed", &mut |_, _| true).unwrap();
        assert_eq!(fs::read(plan.settings.join(FILE_NAME)).unwrap(), b"other");
        assert_eq!(fs::read(plan.app()).unwrap(), b"new");
        assert_eq!(fs::read(plan.uninstaller()).unwrap(), b"changed");
        assert_eq!(fs::read(plan.dir.join(FILE_NAME)).unwrap(), b"other");
        assert!(registered(plan) && !startup(plan));
    })
}

#[test]
fn removal_preserves_foreign_files_and_respects_settings_choice() {
    isolated(|plan| {
        install(plan);
        let foreign = plan.dir.join("notes.txt");
        fs::write(&foreign, b"keep").unwrap();
        fs::create_dir(&plan.settings).unwrap();
        for name in ["settings.ini", "presets.ini", "crosswave.log", "shaders.bin", FILE_NAME, "mine.txt"] {
            fs::write(plan.settings.join(name), b"settings").unwrap();
        }
        shell::shortcut(&plan.shortcut, &foreign).unwrap();
        plan.options.uninstall = true;
        plan.run(&mut |_, _| true).unwrap();
        assert!(plan.settings.join("settings.ini").is_file());
        assert!(plan.settings.join("presets.ini").is_file());
        assert_eq!(fs::read_dir(&plan.settings).unwrap().count(), 3);
        plan.options.remove_settings = true;
        plan.run(&mut |_, _| true).unwrap();
        assert_eq!(fs::read_dir(&plan.settings).unwrap().count(), 1);
        assert!(plan.settings.join("mine.txt").is_file());
        assert!(shell::points_to(&plan.shortcut, &foreign).unwrap());
        assert_eq!(fs::read_dir(&plan.dir).unwrap().count(), 1);
        assert_eq!(fs::read(foreign).unwrap(), b"keep");
    })
}

#[test]
fn another_programs_files_are_never_touched() {
    isolated(|plan| {
        fs::create_dir(&plan.dir).unwrap();
        fs::write(plan.uninstaller(), b"theirs").unwrap();
        let error = plan.install(b"app", Some(b"data"), b"setup", &mut |_, _| true).unwrap_err();
        assert!(error.code == 2 && error.message.contains("another program"));
        plan.options.uninstall = true;
        assert_eq!(plan.run(&mut |_, _| true).unwrap_err().code, 2);
        assert_eq!(fs::read(plan.uninstaller()).unwrap(), b"theirs");
        assert_eq!(fs::read_dir(&plan.dir).unwrap().count(), 1);
        assert!(!startup(plan) && !registered(plan));
    })
}

#[test]
fn removal_ignores_letter_case() {
    isolated(|plan| {
        install(plan);
        plan.options.uninstall = true;
        plan.dir = plan.dir.to_string_lossy().to_uppercase().into();
        plan.run(&mut |_, _| true).unwrap();
        assert!(!plan.dir.exists() && !plan.shortcut.exists());
        assert!(!startup(plan) && !registered(plan));
    })
}

#[test]
fn the_same_folder_is_recognised_in_another_spelling() {
    isolated(|plan| {
        install(plan);
        let (app, detour) = (plan.app(), plan.dir.join("..").join("Install folder").join("crosswave.exe"));
        assert!(same_path(&app, &detour) && shell::points_to(&plan.shortcut, &detour).unwrap());
        assert!(!same_path(&app, &plan.uninstaller()));
        // Windows keeps the path of what starts with it in quotation marks.
        let quoted = |path: &Path| registry::Value::text(&format!("\"{}\"", path.display()));
        assert!(quoted(&app).is_path(&quoted(&detour)));
        fs::remove_file(&app).unwrap();
        assert!(!same_path(&app, &detour) && same_path(&app, &plan.app()));
    })
}

#[test]
fn an_update_stays_in_its_folder() {
    isolated(|plan| {
        assert_eq!(registry::location(&plan.prefix), None);
        install(plan);
        assert_eq!(registry::location(&plan.prefix), Some(plan.dir.clone()));
    });
    let (here, there) = (Path::new(r"C:\Here"), Path::new(r"D:\There"));
    let place = |chosen, registered: Option<&Path>, uninstall| {
        place(chosen, registered.map(Into::into), here.into(), uninstall).map_err(|e| e.code)
    };
    assert_eq!(place(None, None, false).unwrap(), here);
    for uninstall in [false, true] {
        assert_eq!(place(None, Some(there), uninstall).unwrap(), there);
    }
    assert_eq!(place(Some(Path::new(r"d:\there\")), Some(there), false).unwrap(), Path::new(r"d:\there"));
    assert_eq!(place(Some(here), Some(there), false), Err(2));
    assert_eq!(place(Some(here), Some(there), true).unwrap(), here);
    assert_eq!(place(Some(Path::new(r"C:\")), None, false), Err(2));
}

#[test]
fn discovery_and_validation() {
    isolated(|plan| {
        fs::create_dir(&plan.dir).unwrap();
        fs::create_dir(&plan.settings).unwrap();
        let beside = plan.dir.join("PS3UPDAT.PUP");
        let download = plan.settings.join("PS3UPDAT.PUP");
        let pick = || import::suggest(&[Some(&plan.dir), Some(&plan.settings)]);
        assert!(pick().is_none());
        fs::write(&download, b"wrong").unwrap();
        assert_eq!(pick(), Some(download.clone()));
        fs::write(&beside, b"wrong").unwrap();
        assert_eq!(pick(), Some(beside.clone()));
        assert_eq!(Failure::from(import::inspect(&beside).unwrap_err()).code, 4);
    })
}

#[test]
fn real_update_when_supplied() {
    let Some(pup) = env::var_os("CROSSWAVE_PUP") else {
        eprintln!("Set CROSSWAVE_PUP to check firmware extraction.");
        return;
    };
    isolated(|plan| {
        let path = Path::new(&pup);
        let version = import::inspect(path).unwrap();
        assert_eq!(firmware::build(path, &mut |p, _| p < 10).unwrap_err().code, 1);
        let mut last = 0;
        let bytes = firmware::build(path, &mut |p, _| {
            assert!(p >= last);
            last = p;
            true
        })
        .unwrap();
        let assets = crosswave_assets::Assets::from_bytes(&bytes).unwrap();
        assert_eq!(assets.firmware_version(), version);
        plan.install(b"app", Some(&bytes), b"setup", &mut |_, _| true).unwrap();
        plan.install(b"new", None, b"changed", &mut |_, _| true).unwrap();
        assert_eq!(fs::read(plan.dir.join(FILE_NAME)).unwrap(), bytes);
    })
}
