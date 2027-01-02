use super::*;
use std::fs;

fn parse(text: &str) -> Result<Option<Plan>> {
    Plan::parse(text.split_whitespace().map(OsString::from).collect(), &[])
}

/// An empty folder with something that looks like Wallpaper Engine, which disappears again.
struct Folder(PathBuf);

impl Folder {
    fn wallpaper(&self) -> PathBuf {
        let own = self.0.join(r"engine\projects\myprojects\crosswave-export");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("index.html"), include_bytes!("../../../../wallpaper-engine/index.html")).unwrap();
        own
    }

    fn new(name: &str) -> Self {
        let path = Path::new(env!("OUT_DIR")).join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("engine")).unwrap();
        fs::write(path.join("engine").join("wallpaper32.exe"), "").unwrap();
        Self(path)
    }
}

#[test]
fn large_text_stays_above_the_buttons() {
    let engine = PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine");
    let wallpaper = Some(engine.join(r"projects\myprojects\crosswave-export"));
    let mut plan = Plan { engine: Some(engine), several: true, ..Plan::default() };
    plan.found.wallpaper = wallpaper;
    plan.source.known = true;
    for scale in [1., 1.25, 1.5, 2., 2.25] {
        for page in [Page::Options, Page::Welcome, Page::Firmware, Page::Confirm, Page::Done] {
            plan.removing = page == Page::Confirm;
            let nodes = ui::layout(plan.clone(), page, scale);
            let footer = nodes.iter().find(|n| matches!(n.name.as_str(), "Cancel" | "Finish")).unwrap().rect.y;
            let end = nodes.iter().take_while(|n| n.rect.y != footer).map(|n| n.rect.bottom()).fold(0., f32::max);
            assert!(end < footer, "{scale} {page:?}: {end} reaches the footer at {footer}");
        }
    }
}

#[test]
fn nobody_takes_this_for_the_setup_of_the_app() {
    let says = |installed, page, text: &str| {
        let plan = Plan { engine: Some(PathBuf::from(r"C:\engine")), installed, ..Plan::default() };
        ui::layout(plan, page, 1.).iter().any(|node| node.name.contains(text))
    };
    assert!(says(false, Page::Welcome, "The Crosswave app has its own setup"));
    assert!(says(false, Page::Done, "-windows-setup.exe"));
    assert!(!says(true, Page::Done, "-windows-setup.exe"));
}

#[test]
fn removal_finds_the_wallpaper_in_the_second_engine() {
    let (a, b) = (Folder::new("first"), Folder::new("second"));
    let own = b.wallpaper();
    let mut plan = parse("--quiet --uninstall").unwrap().unwrap();
    plan.detect(vec![a.0.join("engine"), b.0.join("engine")]);
    plan.refresh().unwrap();
    plan.run(&mut |_, _| true).unwrap();
    assert!(!own.exists());
    let nodes = ui::layout(plan, Page::Confirm, 1.);
    assert!(nodes.iter().any(|n| n.name.contains(&own.display().to_string()) && n.name.contains("another")));
}

#[test]
fn removal_names_an_empty_folder_too() {
    let engine = PathBuf::from(r"C:\Games\wallpaper_engine");
    let plan = Plan { engine: Some(engine.clone()), removing: true, several: true, ..Plan::default() };
    let nodes = ui::layout(plan, Page::Confirm, 1.);
    assert!(nodes.iter().any(|n| n.name.contains(&engine.display().to_string()) && n.name.contains("another")));
    assert!(!nodes.iter().any(|n| n.name == "Back"));
}

#[test]
fn removal_from_welcome_can_go_back_and_recheck_the_data() {
    let folder = Folder::new("back");
    folder.wallpaper();
    let mut plan = Plan { engine: Some(folder.0.join("engine")), ..Plan::default() };
    plan.refresh().unwrap();
    plan.source = Source { pup: Some("chosen.pup".into()), chosen: true, known: true, keep: false };
    ui::back_from_remove(plan, REMOVE);
}

#[test]
fn damaged_wave_data_does_not_hide_the_engine() {
    let folder = Folder::new("damaged");
    let data = folder.wallpaper().join("data.js");
    fs::write(&data, [0xff]).unwrap();
    let engine = folder.0.join("engine");
    let mut plan = Plan { engine: Some(engine.clone()), quiet: true, ..Plan::default() };
    plan.source.pup = env::var_os("CROSSWAVE_PUP").map(PathBuf::from);
    plan.source.chosen = true;
    plan.refresh().unwrap();
    assert!(plan.ready() && !plan.source.known && !plan.source.keep);
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _held = fs::OpenOptions::new().read(true).share_mode(0).open(&data).unwrap();
        plan.select(&engine, &[]);
        assert!(plan.ready() && !plan.source.known && plan.found.wallpaper.is_some());
    }
    if plan.source.pup.is_some() && crosswave_export::Page::embedded().is_ok() {
        plan.run(&mut |_, _| true).unwrap();
        assert!(plan.known().unwrap().is_some());
    }
}

#[test]
fn setup_checks_the_look_before_building_wave_data() {
    if crosswave_export::Page::embedded().is_err() {
        return eprintln!("skipped: needs CROSSWAVE_PAGE");
    }
    let folder = Folder::new("early");
    let mut plan = Plan { engine: Some(folder.0.join("engine")), app: vec![folder.0.clone()], ..Plan::default() };
    plan.source.pup = env::var_os("CROSSWAVE_PUP").map(PathBuf::from);
    fs::write(folder.0.join("settings.ini"), [0xff, 0xfe]).unwrap();
    let error = plan.run(&mut |_, _| false).unwrap_err();
    assert_eq!(error.code, 6);
    assert!(error.message.contains("settings.ini"));
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn command_lines() {
    let plan = parse("--quiet --pup a.pup").unwrap().unwrap();
    assert!(plan.quiet && !plan.removing && plan.source.pup.as_deref() == Some(Path::new("a.pup")));
    assert!(parse("--uninstall").unwrap().unwrap().removing);
    assert!(parse("--quiet --help").unwrap().is_none());
    for bad in ["--pup", "--pup --quiet", "--pup a --pup b", "--uninstall --pup a", "--startup"] {
        assert_eq!(parse(bad).err().unwrap().code, 2, "{bad}");
    }
    assert_eq!(parse(r"--dir C:\Windows").err().unwrap().code, 3);
}

#[test]
fn the_look_of_the_app_goes_along() {
    let folder = Folder::new("look");
    let plan = Plan { app: vec![folder.0.clone()], ..Plan::default() };
    assert!(plan.look().unwrap() == (Settings::default(), Presets::default()) && !plan.has_app());
    fs::write(folder.0.join("settings.ini"), "brightness = 0.5\n").unwrap();
    fs::write(folder.0.join("presets.ini"), "[Mine]\nmusic_strength = 1.5\n").unwrap();
    let (settings, presets) = plan.look().unwrap();
    assert!(settings.brightness == 0.5 && presets.names().eq(["Mine"]) && plan.has_app());
}

#[test]
fn failures_say_what_to_do() {
    let folder = Folder::new("failures");
    let fail = |plan: Plan| plan.run(&mut |_, _| true).unwrap_err();
    assert_eq!(fail(Plan::default()).code, 3);
    let plan = Plan { engine: Some(folder.0.join("engine")), ..Plan::default() };
    if crosswave_export::Page::embedded().is_err() {
        assert!(fail(plan.clone()).message.contains("development build"));
        return eprintln!("skipped: built without CROSSWAVE_PAGE");
    }
    assert!(fail(plan.clone()).message.contains("Choose your PS3 update file"));
    let keep = Source { keep: true, ..Source::default() };
    assert_eq!(fail(Plan { source: keep, ..plan.clone() }).code, 4);
    assert!(plan.found.wallpaper.is_none());
}

/// With a real update file: installs, updates from the wallpaper's own wave data, and removes.
#[test]
fn the_wallpaper_comes_and_goes() {
    let Some(pup) = env::var_os("CROSSWAVE_PUP").filter(|_| crosswave_export::Page::embedded().is_ok()) else {
        return eprintln!("skipped: needs CROSSWAVE_PUP and CROSSWAVE_PAGE");
    };
    let folder = Folder::new("install");
    let engine = folder.0.join("engine");
    let mut plan = Plan { engine: Some(engine.clone()), ..Plan::default() };
    plan.source.pup = Some(pup.into());
    assert!(plan.run(&mut |percent, _| percent < 90).is_err_and(|e| e.code == 1) && plan.found.wallpaper.is_none());
    let made = plan.run(&mut |_, _| true).unwrap();
    plan.finished(made);
    let pack = plan.known().unwrap().unwrap();

    plan.source = Source { keep: true, ..Source::default() };
    plan.run(&mut |_, _| true).unwrap();
    assert!(plan.known().unwrap() == Some(pack));
    assert_eq!(fs::read_dir(engine.join(r"projects\myprojects")).unwrap().count(), 1);

    plan.removing = true;
    plan.run(&mut |_, _| true).unwrap();
    assert_eq!(fs::read_dir(engine.join(r"projects\myprojects")).unwrap().count(), 0);
    plan.run(&mut |_, _| true).unwrap();
}

#[test]
fn unreadable_settings_and_presets_stop_setup() {
    let folder = Folder::new("unreadable");
    let plan = Plan { app: vec![folder.0.clone()], ..Plan::default() };
    for name in ["settings.ini", "presets.ini"] {
        let path = folder.0.join(name);
        fs::write(&path, [0xff]).unwrap();
        let error = plan.look().unwrap_err();
        assert!(error.message.contains(name));
        assert!(error.details.contains(&path.display().to_string()), "{error:?}");
        fs::write(&path, [0]).unwrap();
        assert!(plan.look().unwrap_err().message.contains(name));
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(plan.look().unwrap_err().message.contains(name));
        fs::remove_dir(path).unwrap();
    }
    for text in ["[Mine]\n".repeat(1001), " ".repeat((1 << 20) + 1)] {
        fs::write(folder.0.join("presets.ini"), text).unwrap();
        assert!(plan.look().unwrap_err().message.contains("1,000"));
    }
}

#[test]
fn browse_clears_the_old_target_and_removes_only_the_confirmed_folder() {
    let folder = Folder::new("confirm");
    let engine = folder.0.join("engine");
    let own = engine.join(r"projects\myprojects\crosswave-export-3");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("index.html"), include_bytes!("../../../../wallpaper-engine/index.html")).unwrap();
    let mut plan = Plan { removing: true, ..Plan::default() };
    plan.select(&engine, &[]);
    assert!(plan.ready());
    assert_eq!(plan.found.wallpaper.as_ref(), Some(&own));
    plan.select(&folder.0.join("wrong"), &[]);
    assert!(!plan.ready() && plan.engine.is_none() && plan.found.wallpaper.is_none());
    assert!(plan.run(&mut |_, _| true).is_err() && own.exists());
    plan.select(&engine, &[]);
    let other = own.with_file_name("crosswave-export");
    fs::rename(&own, &other).unwrap();
    assert!(plan.run(&mut |_, _| true).is_err() && other.exists());
    plan.select(&engine, &[]);
    assert_eq!(plan.found.wallpaper.as_ref(), Some(&other));
    plan.run(&mut |_, _| true).unwrap();
    assert!(!other.exists());
}

#[test]
fn switching_folders_rechecks_reuse_and_keeps_the_chosen_update() {
    let Some(path) = env::var_os("CROSSWAVE_PACK") else { return eprintln!("skipped: needs CROSSWAVE_PACK") };
    let (a, b) = (Folder::new("reuse"), Folder::new("empty"));
    let (engine, empty) = (a.0.join("engine"), b.0.join("engine"));
    let page = crosswave_export::Page {
        document: include_bytes!("../../../../wallpaper-engine/index.html").to_vec(),
        ..Default::default()
    };
    crosswave_export::export(&page, &engine, &fs::read(path).unwrap(), &Settings::default(), &Presets::default())
        .unwrap();
    let mut plan = Plan::default();
    plan.select(&empty, &[]);
    assert!(!plan.source.keep && !plan.source.known);
    plan.select(&engine, &[]);
    assert!(plan.source.keep && plan.source.known);
    plan.select(&empty, &[]);
    assert!(!plan.source.keep && !plan.source.known);
    let pup = PathBuf::from("chosen.pup");
    plan.source.pup = Some(pup.clone());
    plan.source.chosen = true;
    plan.select(&engine, &[]);
    assert!(plan.source.known && !plan.source.keep);
    assert_eq!(plan.source.pup, Some(pup));
}
