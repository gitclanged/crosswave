//! Only the values owned by setup are changed. Keep their old types and bytes for rollback.
use crate::install::{Plan, same_path};
use std::{io, path::PathBuf};
use windows::{
    Win32::{Foundation::*, System::Registry::*},
    core::HSTRING,
};

/// Where Windows keeps its list of programs and what starts with it.
pub const PREFIX: &str = r"Software\Microsoft\Windows\CurrentVersion";

#[derive(PartialEq, Debug)]
pub struct Value(REG_VALUE_TYPE, Vec<u8>);
impl Value {
    pub fn text(s: &str) -> Self {
        Self(REG_SZ, s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())
    }
    fn number(n: u32) -> Self {
        Self(REG_DWORD, n.to_le_bytes().to_vec())
    }
    fn as_path(&self) -> Option<PathBuf> {
        let units: Vec<_> = self.1.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        let text = String::from_utf16(&units).ok()?;
        // Windows starts programs by a path in quotation marks, which are not part of it.
        (self.0 == REG_SZ).then(|| text.trim_end_matches('\0').trim_matches('"').into())
    }
    pub fn is_path(&self, other: &Self) -> bool {
        self.as_path().zip(other.as_path()).is_some_and(|(a, b)| same_path(&a, &b))
    }
}

/// The folder of the present installation, if there is one.
pub fn location(prefix: &str) -> Option<PathBuf> {
    let value = read(&format!(r"{prefix}\Uninstall\Crosswave"), "InstallLocation").ok()??;
    value.as_path().filter(|dir| dir.is_absolute())
}

pub fn startup(prefix: &str) -> bool {
    read(&format!(r"{prefix}\Run"), "Crosswave").is_ok_and(|value| value.is_some())
}

pub fn read(key: &str, name: &str) -> io::Result<Option<Value>> {
    let mut bytes = vec![0; 65536];
    let mut len = bytes.len() as u32;
    let mut kind = REG_NONE;
    // SAFETY: Both strings are terminated. The byte count exactly describes the output buffer.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_ANY | RRF_NOEXPAND,
            Some(&mut kind),
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    if matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        return Ok(None);
    }
    status.ok()?;
    bytes.truncate(len as usize);
    Ok(Some(Value(kind, bytes)))
}

fn write(key: &str, name: &str, value: Option<&Value>) -> io::Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    // SAFETY: The value's bytes and terminated names live through the synchronous registry calls.
    unsafe {
        if let Some(Value(kind, data)) = value {
            RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, kind.0, Some(data.as_ptr().cast()), data.len() as u32)
                .ok()?;
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name).ok()?;
        }
    }
    Ok(())
}

fn prune(key: &str) -> io::Result<()> {
    let name = HSTRING::from(key);
    let mut handle = HKEY::default();
    let (mut keys, mut values) = (0, 0);
    // SAFETY: Query counts through an open key, closed before any deletion. Never delete a subtree.
    unsafe {
        let status = RegOpenKeyExW(HKEY_CURRENT_USER, &name, None, KEY_READ, &mut handle);
        if matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
            return Ok(());
        }
        status.ok()?;
        let query = RegQueryInfoKeyW(
            handle,
            None,
            None,
            None,
            Some(&mut keys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        );
        let _ = RegCloseKey(handle);
        query.ok()?;
        if keys == 0 && values == 0 {
            RegDeleteKeyW(HKEY_CURRENT_USER, &name).ok()?;
        }
    }
    Ok(())
}

pub struct Changes {
    uninstall: String,
    saved: Vec<(String, &'static str, Option<Value>)>,
}

impl Changes {
    fn set(&mut self, key: &str, name: &'static str, new: Option<Value>) -> io::Result<()> {
        let old = read(key, name)?;
        if old != new {
            write(key, name, new.as_ref())?;
            self.saved.push((key.into(), name, old));
        }
        Ok(())
    }

    pub fn apply(plan: &Plan, size: u64) -> io::Result<Self> {
        let key = format!(r"{}\Uninstall\Crosswave", plan.prefix);
        let run = format!(r"{}\Run", plan.prefix);
        let mut changes = Self { uninstall: key.clone(), saved: vec![] };
        let app = format!("\"{}\"", plan.app().display());
        let uninstall = format!("\"{}\"", plan.uninstaller().display());
        let location = Value::text(&plan.dir.to_string_lossy());
        let removing = plan.options.uninstall;
        let startup = Value::text(&app);
        if !removing || read(&run, "Crosswave")?.is_some_and(|value| value.is_path(&startup)) {
            changes.set(&run, "Crosswave", (!removing && plan.startup).then_some(startup))?;
        }
        if removing && !read(&key, "InstallLocation")?.is_some_and(|value| value.is_path(&location)) {
            return Ok(changes);
        }
        for (name, value) in [
            ("DisplayName", Value::text("Crosswave")),
            ("DisplayVersion", Value::text(env!("CARGO_PKG_VERSION"))),
            ("Publisher", Value::text("Crosswave")),
            ("DisplayIcon", Value::text(&format!("{app},0"))),
            ("EstimatedSize", Value::number(size.div_ceil(1024) as u32)),
            ("InstallLocation", location),
            ("UninstallString", Value::text(&uninstall)),
            ("QuietUninstallString", Value::text(&format!("{uninstall} --quiet"))),
            ("NoModify", Value::number(1)),
            ("NoRepair", Value::number(1)),
        ] {
            changes.set(&key, name, (!removing).then_some(value))?;
        }
        if removing {
            prune(&key)?;
        }
        Ok(changes)
    }
    pub fn commit(mut self) {
        self.saved.clear()
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        if !self.saved.is_empty() {
            for (key, name, value) in self.saved.iter().rev() {
                let _ = write(key, name, value.as_ref());
            }
            let _ = prune(&self.uninstall);
        }
    }
}
