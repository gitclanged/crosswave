//! `#MNU_1.0` settings text.
//!
//! One `key:type:value` item per line. Keys may contain spaces; lines end in LF or CRLF and may
//! have trailing spaces. The only types in the firmware are `int` and `float`.

use std::fmt;

/// Why settings text could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MnuError {
    /// The text does not start with a `#MNU_` line, or is not UTF-8.
    NotMnu,
    /// The given line (counted from 1) is not a valid item.
    BadLine(usize),
}

impl fmt::Display for MnuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotMnu => f.write_str("not an MNU settings file"),
            Self::BadLine(line) => write!(f, "invalid setting on line {line}"),
        }
    }
}

impl std::error::Error for MnuError {}

/// A setting's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `int`
    Int(i32),
    /// `float`, always finite.
    Float(f32),
    /// Any other type, unparsed.
    Other {
        /// Name of the type.
        kind: String,
        /// Text of the value.
        text: String,
    },
}

/// One line of a settings file.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Name, such as `FFD SCALE1 X`.
    pub key: String,
    /// Value.
    pub value: Value,
}

/// A parsed settings file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// All items in file order, including repeated keys.
    pub items: Vec<Item>,
}

impl Settings {
    /// Parses a settings file.
    ///
    /// Further `#` lines after the first are skipped, so concatenated files read as one.
    pub fn parse(data: &[u8]) -> Result<Self, MnuError> {
        let text = str::from_utf8(data).map_err(|_| MnuError::NotMnu)?;
        if !text.starts_with("#MNU_") {
            return Err(MnuError::NotMnu);
        }
        let items = text
            .lines()
            .enumerate()
            .map(|(i, line)| (i + 1, line.trim()))
            .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
            .map(|(number, line)| parse_item(line).ok_or(MnuError::BadLine(number)))
            .collect::<Result<_, _>>()?;
        Ok(Self { items })
    }

    /// Looks up a value. The last one wins if the key is repeated.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.items.iter().rev().find(|item| item.key == key).map(|item| &item.value)
    }

    /// Looks up a number of either type as a float.
    pub fn float(&self, key: &str) -> Option<f32> {
        match self.get(key)? {
            Value::Float(v) => Some(*v),
            Value::Int(v) => Some(*v as f32),
            Value::Other { .. } => None,
        }
    }

    /// Looks up an `int`.
    pub fn int(&self, key: &str) -> Option<i32> {
        match self.get(key)? {
            Value::Int(v) => Some(*v),
            _ => None,
        }
    }
}

fn parse_item(line: &str) -> Option<Item> {
    let mut parts = line.splitn(3, ':').map(str::trim);
    let (key, kind, text) = (parts.next()?, parts.next()?, parts.next()?);
    if key.is_empty() {
        return None;
    }
    let value = match kind {
        "int" => Value::Int(text.parse().ok()?),
        "float" => Value::Float(text.parse().ok().filter(|v: &f32| v.is_finite())?),
        _ => Value::Other { kind: kind.to_owned(), text: text.to_owned() },
    };
    Some(Item { key: key.to_owned(), value })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_newline_styles_and_trailing_spaces() {
        for newline in ["\n", "\r\n"] {
            let text = ["#MNU_1.0", "POS X:float:-3.25 ", "SHOW FFD:int:1", "", ""].join(newline);
            let s = Settings::parse(text.as_bytes()).unwrap();
            assert_eq!(s.items.len(), 2);
            assert_eq!(s.float("POS X"), Some(-3.25));
            assert_eq!(s.int("SHOW FFD"), Some(1));
            assert_eq!(s.float("SHOW FFD"), Some(1.0));
            assert_eq!(s.int("POS X"), None);
            assert_eq!(s.get("absent"), None);
        }
    }

    #[test]
    fn keeps_repeated_keys_and_unknown_types() {
        let text = b"#MNU_1.0\na:int:1\n#MNU_1.0\na:int:2\nb:string:x:y\nc:float:-2.5e-05";
        let s = Settings::parse(text).unwrap();
        assert_eq!(s.items.len(), 4);
        assert_eq!(s.int("a"), Some(2));
        assert_eq!(s.float("c"), Some(-2.5e-05));
        let other = Value::Other { kind: "string".into(), text: "x:y".into() };
        assert_eq!(s.get("b"), Some(&other));
    }

    #[test]
    fn rejects_bad_text() {
        assert_eq!(Settings::parse(b""), Err(MnuError::NotMnu));
        assert_eq!(Settings::parse(b"a:int:1"), Err(MnuError::NotMnu));
        assert_eq!(Settings::parse(b"#MNU_1.0\n\xff"), Err(MnuError::NotMnu));
        for line in ["a", "a:int", ":int:1", "a:int:1.5", "a:float:nan", "a:float:inf", "a:float:"] {
            let text = format!("#MNU_1.0\nok:int:1\n{line}");
            assert_eq!(Settings::parse(text.as_bytes()), Err(MnuError::BadLine(3)), "{line}");
        }
    }
}
