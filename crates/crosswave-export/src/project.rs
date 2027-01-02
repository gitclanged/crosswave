//! Wallpaper Engine's `project.json`, made from the shared table of settings, the user's look and their presets.

use std::fmt::Write as _;

use crosswave_core::presets::{CHOICE, Presets};
use crosswave_core::settings::{DESCRIPTORS, Descriptor, Kind, Rgb, Scope, Settings};

/// Prefix for the group headings, which share a namespace with the settings.
const GROUP_PREFIX: &str = "group_";

/// Leaving out Wallpaper Engine's own tags discourages publishing a personal copy.
const TAG: &str = "Personal copy, do not upload";

/// The present look becomes the default of each setting. Wallpaper Engine keeps what the user changes there elsewhere.
pub fn generate(settings: &Settings, presets: &Presets) -> String {
    let (worn, settings) = presets.take_off(settings);
    let mut properties = Vec::new();
    let mut order = 100;
    let mut add = |key: &str, body: String| {
        properties.push(format!("      {}: {{ \"order\": {order}, {body} }}", quote(key)));
        order += 1;
    };
    let mut open_group = "";
    for d in DESCRIPTORS.iter().filter(|d| d.scope != Scope::AppOnly) {
        if d.stored_group() != open_group {
            if !open_group.is_empty() {
                add(&format!("{GROUP_PREFIX}{}_end", slug(open_group)), "\"type\": \"groupend\"".to_owned());
            }
            open_group = d.stored_group();
            let title = quote(d.group);
            add(&format!("{GROUP_PREFIX}{}", slug(open_group)), format!("\"type\": \"group\", \"text\": {title}"));
        }
        let mode = d.key == "music_mode";
        let value = match worn.filter(|_| mode) {
            Some(name) => format!("{CHOICE}{name}"),
            None => settings.get(d.key).unwrap_or_default(),
        };
        add(d.key, property(d, &value, if mode { Some(presets) } else { None }));
    }
    add(&format!("{GROUP_PREFIX}{}_end", slug(open_group)), "\"type\": \"groupend\"".to_owned());

    format!(
        r#"{{
  "title": "Crosswave",
  "description": "A personal copy of the PS3 menu wave, made on this PC from its owner's PS3 update file. It contains data that belongs to Sony, so do not upload it.",
  "type": "web",
  "file": "index.html",
  "preview": "preview.png",
  "tags": ["{TAG}"],
  "visibility": "private",
  "general": {{
    "supportsaudioprocessing": true,
    "properties": {{
{}
    }}
  }}
}}
"#,
        properties.join(",\n")
    )
}

/// When a setting matters, which may depend on a setting that depends on another.
fn condition(d: &Descriptor) -> Option<String> {
    let (key, values) = d.visible_if?;
    let parent = DESCRIPTORS.iter().find(|d| d.key == key)?;
    let is = |value| match parent.kind {
        Kind::Toggle { .. } => format!("{key}.value == {value}"),
        _ => format!("{key}.value == '{value}'"),
    };
    let own = values.split('|').map(is).collect::<Vec<_>>().join(" || ");
    let own = if values.contains('|') { format!("({own})") } else { own };
    Some(condition(parent).map_or(own.clone(), |first| format!("{first} && {own}")))
}

/// `value` is in the form of the settings file. Saved presets come right after Auto, as in the app.
fn property(d: &Descriptor, value: &str, presets: Option<&Presets>) -> String {
    let mut body = format!("\"text\": {}, ", quote(d.label));
    if let Some(condition) = condition(d) {
        let _ = write!(body, "\"condition\": {}, ", quote(&condition));
    }
    let _ = match d.kind {
        Kind::Toggle { .. } => write!(body, "\"type\": \"bool\", \"value\": {value}"),
        Kind::Slider { min, max, step, .. } => {
            let whole = step.fract() == 0.0;
            write!(
                body,
                "\"type\": \"slider\", \"value\": {value}, \"min\": {min}, \"max\": {max}, \"step\": {step}, \
                 \"fraction\": {}, \"precision\": {}",
                !whole,
                if whole { 0 } else { 2 },
            )
        }
        Kind::Color { default } => {
            let [r, g, b] = Rgb::parse(value).unwrap_or(default).0;
            write!(body, "\"type\": \"color\", \"value\": \"{r} {g} {b}\"")
        }
        Kind::Choice { options, .. } => {
            let option =
                |value: &str, label: &str| format!("{{ \"label\": {}, \"value\": {} }}", quote(label), quote(value));
            let mut list: Vec<String> = options.iter().map(|(value, label)| option(value, label)).collect();
            let saved = presets.iter().flat_map(|presets| presets.names());
            list.splice(1..1, saved.map(|name| option(&format!("{CHOICE}{name}"), name)));
            write!(body, "\"type\": \"combo\", \"value\": {}, \"options\": [{}]", quote(value), list.join(", "))
        }
    };
    body
}

fn slug(text: &str) -> String {
    text.to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), "_")
}

/// Text for JSON and JavaScript.
pub fn quote(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crosswave_core::settings::MUSIC_MANUAL;

    /// The value of a property, as it stands in the file.
    fn value<'a>(json: &'a str, key: &str) -> &'a str {
        let line = json.lines().find(|line| line.starts_with(&format!("      \"{key}\": {{"))).unwrap();
        let value = line.split_once("\"value\": ").unwrap().1;
        value.split([',', '}']).next().unwrap().trim()
    }

    #[test]
    fn every_shared_setting_is_offered_once() {
        let json = generate(&Settings::default(), &Presets::default());
        assert!(json.contains("\"supportsaudioprocessing\": true"));
        for d in DESCRIPTORS {
            let expected = usize::from(d.scope != Scope::AppOnly);
            assert_eq!(json.matches(&format!("\n      \"{}\": {{", d.key)).count(), expected, "{}", d.key);
        }
        assert_eq!(json.matches("\"type\": \"group\"").count(), json.matches("\"type\": \"groupend\"").count());
    }

    #[test]
    fn the_present_look_is_the_default() {
        let plain = Settings::default();
        let mut look = plain.clone();
        for (key, value) in [
            ("wave_speed", "1.85"),
            ("hue_shift", "-40"),
            ("color_mode", "custom"),
            ("color_top", "#ff8000"),
            ("sparkles_enabled", "false"),
            ("music_enabled", "true"),
            ("music_mode", "embers"),
            // Only the app has this one.
            ("frame_rate", "30"),
        ] {
            look.set(key, value).unwrap();
        }
        let json = generate(&look, &Presets::default());
        for (key, want) in [
            ("wave_speed", "1.85"),
            ("hue_shift", "-40"),
            ("color_mode", "\"custom\""),
            ("color_top", "\"1 0.5019608 0\""),
            ("sparkles_enabled", "false"),
            ("music_mode", "\"embers\""),
            ("saturation", "1"),
        ] {
            assert_eq!(value(&json, key), want, "{key}");
        }
        // What the page gets back from Wallpaper Engine is the same look again.
        let mut read = plain;
        for d in DESCRIPTORS.iter().filter(|d| d.scope != Scope::AppOnly) {
            read.set(d.key, value(&json, d.key).trim_matches('"')).unwrap();
        }
        read.frame_rate = 30.0;
        assert_eq!(read, look);
    }

    #[test]
    fn saved_presets_are_further_choices() {
        let own = Settings { music_enabled: true, music_mode: MUSIC_MANUAL, music_form: 3, ..Settings::default() };
        let loud = Settings { music_strength: 1.5, music_form: 2, ..own.clone() };
        let mut presets = Presets::default();
        presets.save(r#"Bass "room" \ 1"#, &loud);
        presets.save("Ämbient", &own);
        let json = generate(&Settings::default(), &presets);
        let list = json.lines().find(|line| line.contains("\"music_mode\": {")).unwrap();
        assert!(list.contains(
            r#""options": [{ "label": "Auto", "value": "auto" }, { "label": "Bass \"room\" \\ 1", "value": "saved:Bass \"room\" \\ 1" }, { "label": "Ämbient", "value": "saved:Ämbient" }, { "label": "Gentle pulse""#
        ));
        assert!(list.contains(r#"{ "label": "My own settings", "value": "manual" }]"#));
        assert_eq!(json.matches(CHOICE).count(), 2);

        // With a saved preset in use, it is the default, over the settings from before.
        let mut now = Settings { music_strength: 0.5, music_form: 0, ..own };
        presets.choose("bass \"ROOM\" \\ 1", "", &mut now);
        let json = generate(&now, &presets);
        assert!(json.contains(r#""value": "saved:Bass \"room\" \\ 1", "options""#));
        assert_eq!((value(&json, "music_form"), value(&json, "music_strength")), ("\"wave\"", "1"));
    }

    #[test]
    fn nothing_in_the_file_helps_to_publish_it() {
        let json = generate(&Settings::default(), &Presets::default());
        assert!(json.contains("\n  \"tags\": [\"Personal copy, do not upload\"],\n"));
        assert!(json.contains("\n  \"visibility\": \"private\",\n") && json.contains("do not upload it."));
        assert!(!json.contains("workshop") && json.matches("\"tags\"").count() == 1);
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(quote("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}
