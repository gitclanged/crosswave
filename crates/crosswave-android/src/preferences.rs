//! Tab-separated descriptor records. Labels and option values are owned by the core.
use crosswave_core::{
    presets::Presets,
    settings::{DESCRIPTORS, Kind, MUSIC_MANUAL, Settings},
};
use std::fmt::Write as _;

// Descriptions and choice titles may span lines. Escape the record delimiters
// without imposing any formatting rules on new core descriptors.
fn field(text: &str) -> String {
    text.replace('%', "%25").replace('\t', "%09").replace('\r', "%0D").replace('\n', "%0A")
}

pub fn describe(text: &str) -> String {
    let current = Settings::from_text(text).0;
    let defaults = Settings::default();
    let mut out = String::new();
    for d in DESCRIPTORS {
        let Some((label, help)) = d.android else { continue };
        let (parent, expected) = d.visible_if.unwrap_or_default();
        let value = current.get(d.key).unwrap_or_default();
        let default = defaults.get(d.key).unwrap_or_default();
        for text in [d.key, d.group, label, help, parent, expected, &default, &value] {
            out.push_str(&field(text));
            out.push('\t');
        }
        match d.kind {
            Kind::Toggle { .. } => out += "toggle",
            Kind::Color { .. } => out += "colour",
            Kind::Slider { min, max, step, .. } => {
                let _ = write!(out, "slider\t{min}\t{max}\t{step}");
            }
            Kind::Choice { options, .. } => {
                out += "choice";
                for (value, title) in options {
                    let _ = write!(out, "\t{}\t{}", field(value), field(title));
                }
            }
        }
        out.push('\n');
    }
    out
}

pub fn canonical(text: &str) -> String {
    Settings::from_text(text).0.to_text()
}

/// Does something with the user's own presets. `file` is their file, and `text` the present settings. Returns one line
/// each for the new file, the new settings, the preset that these are equal to, whether the settings without a name can
/// come back, whether a built-in preset is on, and then for each name. `Presets.kt` has the actions' names.
pub fn presets(file: &str, text: &str, action: i32, name: &str, new: &str) -> String {
    let mut presets = Presets::from_text(file).0;
    let mut settings = Settings::from_text(text).0;
    match action {
        1 => presets.save(name, &settings),
        2 => presets.choose(name, "", &mut settings),
        3 => presets.rename(name, new),
        4 => presets.remove(name),
        5 => presets.choose_own("", &mut settings),
        6 => settings.adopt_preset(),
        _ => {}
    }
    let manual = settings.music_mode == MUSIC_MANUAL;
    let current = presets.current(&settings).filter(|_| manual).unwrap_or_default();
    let truth = |value: bool| if value { "true" } else { "false" };
    let (own, built_in) = (truth(presets.has_own("", &settings)), truth(settings.has_preset()));
    let mut out = String::new();
    let facts = [&*presets.to_text(), &settings.to_text(), current, own, built_in];
    for line in facts.into_iter().chain(presets.names()) {
        out.push_str(&field(line));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the app reads from the answer.
    fn answer(text: &str) -> Vec<String> {
        let plain =
            |line: &str| line.replace("%09", "\t").replace("%0D", "\r").replace("%0A", "\n").replace("%25", "%");
        text.lines().map(plain).collect()
    }

    #[test]
    fn own_presets_are_kept_chosen_renamed_and_removed() {
        let mine =
            Settings { music_enabled: true, music_mode: MUSIC_MANUAL, music_ripples: 2.0, ..Settings::default() };
        let other = Settings { music_ripples: 0.5, wave_speed: 3.0, ..mine.clone() };
        let first = answer(&presets("", &mine.to_text(), 0, "", ""));
        assert_eq!(first[2..], ["", "true", "false"]);
        let saved = answer(&presets(&first[0], &mine.to_text(), 1, "50% \tdisco ", ""));
        // Everything has a name now, so there is nothing else to go back to.
        assert_eq!(saved[2..], ["50%  disco", "false", "false", "50%  disco"]);

        // Only the visualizer changes, and what had no name is still there.
        let chosen = answer(&presets(&saved[0], &other.to_text(), 2, "50%  disco", ""));
        let settings = Settings::from_text(&chosen[1]).0;
        assert_eq!((settings.music_ripples, settings.wave_speed), (2.0, 3.0));
        assert_eq!(chosen[3], "true");
        let back = answer(&presets(&chosen[0], &chosen[1], 5, "", ""));
        assert_eq!(Settings::from_text(&back[1]).0, other);

        let renamed = answer(&presets(&chosen[0], &chosen[1], 3, "50%  disco", "Club"));
        assert_eq!((&*renamed[2], &renamed[5..]), ("Club", &["Club".to_owned()][..]));
        // Another look is on now, so none of them is marked.
        let auto = Settings { music_mode: 0, ..settings };
        assert_eq!(answer(&presets(&renamed[0], &auto.to_text(), 0, "", ""))[2], "");
        let gone = answer(&presets(&renamed[0], &chosen[1], 4, "Club", ""));
        assert_eq!((&*gone[2], gone.len()), ("", 5));

        // A built-in one can become the user's own.
        let built_in = Settings { music_mode: 3, ..mine };
        assert_eq!(answer(&presets("", &built_in.to_text(), 0, "", ""))[4], "true");
        let adopted = answer(&presets("", &built_in.to_text(), 6, "", ""));
        assert_eq!((&*adopted[4], Settings::from_text(&adopted[1]).0.music_mode), ("false", MUSIC_MANUAL));
    }

    #[test]
    fn the_longest_settings_fit_into_what_the_app_reads() {
        // `readSettings` and the native side stop at 65,536.
        assert!(Settings::default().to_text().encode_utf16().count() < 50_000);
        assert!(describe("").len() < 60_000, "{}", describe("").len());
    }

    #[test]
    fn wire_records_are_complete_and_round_trip() {
        let text = describe("");
        let wanted: Vec<_> = DESCRIPTORS.iter().filter(|d| d.android.is_some()).collect();
        assert_eq!(text.lines().count(), wanted.len());
        let mut edits = String::new();
        for (line, d) in text.lines().zip(wanted) {
            let fields: Vec<_> = line.split('\t').collect();
            let (label, help) = d.android.unwrap();
            assert_eq!(fields[..4], [d.key, d.group, label, help].map(field));
            let (parent, expected) = d.visible_if.unwrap_or_default();
            assert_eq!(fields[4..6], [field(parent), field(expected)]);
            assert_eq!(fields[6], fields[7]);
            assert_eq!(
                fields.len(),
                9 + match d.kind {
                    Kind::Choice { options, .. } => 2 * options.len(),
                    Kind::Slider { .. } => 3,
                    _ => 0,
                }
            );
            let value = Settings::default().get(d.key).unwrap();
            assert_eq!(fields[7], field(&value));
            writeln!(edits, "{} = {}", d.key, value).unwrap();
        }
        assert_eq!(canonical(&edits), Settings::default().to_text());
        assert_eq!(describe(&canonical(&edits)), text);
    }

    #[test]
    fn multiline_help_stays_in_one_field() {
        assert_eq!(field("50%\twide\r\n%09"), "50%25%09wide%0D%0A%2509");
    }

    #[test]
    fn phone_edits_use_core_validation() {
        let s = Settings { pause_on_battery: true, ..Settings::default() };
        let text = canonical(&s.to_text());
        assert_eq!(Settings::from_text(&text).0, s);
        assert_ne!(describe(&text), describe(""));
    }
}
