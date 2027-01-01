//! Generates Wallpaper Engine's `project.json` from the shared settings table.

use std::{fmt::Write as _, ops::Range};

use crosswave_core::settings::{DESCRIPTORS, Descriptor, Kind, Scope};

/// Prefix for the group headings, which share a namespace with the settings.
const GROUP_PREFIX: &str = "group_";

pub fn generate() -> String {
    let mut properties = Vec::new();
    let mut order = 100;
    let mut add = |key: &str, body: String| {
        properties.push(format!("      {}: {{ \"order\": {order}, {body} }}", quote(key)));
        order += 1;
    };
    let mut open_group = "";
    for d in DESCRIPTORS.iter().filter(|d| d.scope != Scope::AppOnly) {
        if d.group != open_group {
            if !open_group.is_empty() {
                add(&format!("{GROUP_PREFIX}{}_end", slug(open_group)), "\"type\": \"groupend\"".to_owned());
            }
            open_group = d.group;
            let title = quote(open_group);
            add(&format!("{GROUP_PREFIX}{}", slug(open_group)), format!("\"type\": \"group\", \"text\": {title}"));
        }
        add(d.key, property(d));
    }
    add(&format!("{GROUP_PREFIX}{}_end", slug(open_group)), "\"type\": \"groupend\"".to_owned());

    format!(
        r#"{{
  "title": "Crosswave",
  "description": "The PS3 menu wave, built from your own firmware file. For personal use: do not publish.",
  "type": "web",
  "file": "index.html",
  "preview": "preview.png",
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

/// Puts new settings into a project file that is already in use. Everything else stays, such as a title that the user has
/// chosen and the number of a Workshop item. Returns nothing if the file is not what Wallpaper Engine writes.
pub fn merge(installed: &str, generated: &str) -> Option<String> {
    let (old, new) = (general(installed)?, general(generated)?);
    Some([&installed[..old.start], &generated[new], &installed[old.end..]].concat())
}

/// Where the value of the outermost `general` is.
fn general(json: &str) -> Option<Range<usize>> {
    let (mut depth, mut start, mut key) = (0, None, "");
    let mut text = None;
    let mut escaped = false;
    for (i, byte) in json.bytes().enumerate() {
        match (text, byte) {
            (Some(_), _) if escaped => escaped = false,
            (Some(_), b'\\') => escaped = true,
            (Some(from), b'"') => {
                if depth == 1 {
                    key = &json[from..i];
                }
                text = None;
            }
            (Some(_), _) => {}
            (None, b'"') => text = Some(i + 1),
            (None, b'{' | b'[') => {
                if depth == 1 && key == "general" && byte == b'{' {
                    start = Some(i);
                }
                depth += 1;
            }
            (None, b'}' | b']') => {
                depth -= 1;
                if let Some(start) = start.filter(|_| depth == 1) {
                    return Some(start..i + 1);
                }
            }
            _ => {}
        }
    }
    None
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

fn property(d: &Descriptor) -> String {
    let mut body = format!("\"text\": {}, ", quote(d.label));
    if let Some(condition) = condition(d) {
        let _ = write!(body, "\"condition\": {}, ", quote(&condition));
    }
    let _ = match d.kind {
        Kind::Toggle { default } => write!(body, "\"type\": \"bool\", \"value\": {default}"),
        Kind::Slider { default, min, max, step } => {
            let whole = step.fract() == 0.0;
            write!(
                body,
                "\"type\": \"slider\", \"value\": {default}, \"min\": {min}, \"max\": {max}, \"step\": {step}, \
                 \"fraction\": {}, \"precision\": {}",
                !whole,
                if whole { 0 } else { 2 },
            )
        }
        Kind::Color { default } => {
            let [r, g, b] = default.0;
            write!(body, "\"type\": \"color\", \"value\": \"{r} {g} {b}\"")
        }
        Kind::Choice { default, options } => {
            let list: Vec<String> = options
                .iter()
                .map(|(value, label)| format!("{{ \"label\": {}, \"value\": {} }}", quote(label), quote(value)))
                .collect();
            write!(
                body,
                "\"type\": \"combo\", \"value\": {}, \"options\": [{}]",
                quote(options[default].0),
                list.join(", ")
            )
        }
    };
    body
}

fn slug(text: &str) -> String {
    text.to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), "_")
}

fn quote(text: &str) -> String {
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

    #[test]
    fn every_shared_setting_is_offered_once() {
        let json = generate();
        assert!(json.contains("\"supportsaudioprocessing\": true"));
        for d in DESCRIPTORS {
            let expected = usize::from(d.scope != Scope::AppOnly);
            assert_eq!(json.matches(&format!("\n      \"{}\": {{", d.key)).count(), expected, "{}", d.key);
        }
        assert_eq!(json.matches("\"type\": \"group\"").count(), json.matches("\"type\": \"groupend\"").count());
    }

    #[test]
    fn a_project_in_use_keeps_everything_but_its_settings() {
        let installed = "{\n\t\"title\" : \"My \\\"general\\\" {wave\",\n\t\"general\" : \n\t{\n\t\t\"properties\" : { \"old\": {} }\n\t},\n\t\"tags\" : [ \"Abstract\" ],\n\t\"workshopid\" : \"1\"\n}";
        let merged = merge(installed, &generate()).unwrap();
        assert!(merged.starts_with("{\n\t\"title\" : \"My \\\"general\\\" {wave\",\n\t\"general\" : \n\t{"));
        assert!(merged.ends_with("},\n\t\"tags\" : [ \"Abstract\" ],\n\t\"workshopid\" : \"1\"\n}"));
        assert!(merged.contains("\"music_form\"") && !merged.contains("\"old\"") && !merged.contains("visibility"));
        assert_eq!(merge(&generate(), &generate()).unwrap(), generate());
        for broken in ["", "}", "{\"general\": 1}", "{\"general\": {", "{\"a\": {\"general\": {}}}"] {
            assert_eq!(merge(broken, &generate()), None, "{broken}");
        }
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(quote("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}
