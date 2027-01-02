use crate::args::Size;
use crosswave_core::desk::Monitor;
use windows::{
    Win32::{
        Devices::Display::*,
        Foundation::{LPARAM, POINT, RECT},
        Graphics::Gdi::*,
        System::Registry::*,
        UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
    },
    core::{BOOL, Error, HSTRING, PCWSTR, Result, w},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Display {
    /// Number for the log.
    pub id: usize,
    /// What Windows calls it at the moment.
    pub source: [u16; 32],
    /// Names the display across restarts.
    pub key: String,
    /// For people.
    pub name: String,
    pub bounds: RECT,
    pub work: RECT,
    pub hz: u32,
}

impl Display {
    /// Only queried when building a shared picture. The system scale is a fallback for missing EDID.
    pub fn monitor(&self) -> Monitor {
        let origin = [self.bounds.left, self.bounds.top];
        let (mut dpi, mut vertical) = (96, 96);
        let mut data = [0u8; 4096];
        let mut bytes = data.len() as u32;
        let key = self.key.replace('#', r"\");
        let path = HSTRING::from(format!(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{key}\Device Parameters"));
        // SAFETY: Both outputs and the bounded registry buffer stay live. The display handle is borrowed.
        let read = unsafe {
            let handle = MonitorFromPoint(POINT { x: origin[0], y: origin[1] }, MONITOR_DEFAULTTONULL);
            let _ = GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical);
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &path,
                w!("EDID"),
                RRF_RT_REG_BINARY,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        let mm = if read.is_ok() && bytes >= 128 { physical_size(&data) } else { [0, 0] };
        Monitor { origin, pixels: self.size().into(), mm, dpi }
    }

    pub fn size(&self) -> Size {
        ((self.bounds.right - self.bounds.left) as u32, (self.bounds.bottom - self.bounds.top) as u32)
    }

    pub fn preview(bounds: RECT) -> Self {
        // Match-display in a movable preview is paced by the flip queue.
        Self {
            id: 0,
            source: [0; 32],
            key: "window".to_owned(),
            name: "Window".to_owned(),
            bounds,
            work: bounds,
            hz: 0,
        }
    }
}

fn physical_size(edid: &[u8; 4096]) -> [u32; 2] {
    // Prefer the first detailed timing's millimetres to the base block's rounded centimetres.
    let [a, b, c] = [66, 67, 68].map(|i| u32::from(edid[i]));
    let mm = [a + ((c >> 4) << 8), b + ((c & 15) << 8)];
    let base = [21, 22].map(|i| 10 * u32::from(edid[i]));
    let plausible = base.contains(&0) || (0..2).all(|i| mm[i].abs_diff(base[i]) * 100 <= base[i] * 15);
    if (edid[54] != 0 || edid[55] != 0) && !mm.contains(&0) && plausible { mm } else { base }
}

#[derive(Default)]
pub struct Monitors {
    names: Vec<[u16; 32]>,
    /// Which screen was connected where when that was last asked, because asking takes long.
    connected: Vec<Connected>,
    known: Vec<([u16; 32], RECT)>,
}

struct Connected {
    source: [u16; 32],
    key: String,
    name: String,
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// The middle of a path such as `\\?\DISPLAY#DELA0B1#4&1f2e&0&UID4352#{guid}`: model and connector.
fn key(path: &str) -> String {
    path.split('#').skip(1).take(2).collect::<Vec<_>>().join("#")
}

fn connected() -> Result<Vec<Connected>> {
    let mut paths = Vec::new();
    // SAFETY: Both arrays have the lengths that are passed with them. Each request starts with its own size and type.
    unsafe {
        // The number of displays can change between the two calls.
        for _ in 0..3 {
            let (mut path_count, mut mode_count) = (0, 0);
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count).ok()?;
            paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            let result = QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            );
            if result.is_ok() {
                paths.truncate(path_count as usize);
                break;
            }
        }
        let header = |kind, size: usize, adapter, id| DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: kind,
            size: size as u32,
            adapterId: adapter,
            id,
        };
        let mut found = Vec::new();
        for path in paths {
            let (source, target) = (path.sourceInfo, path.targetInfo);
            let mut from = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            from.header =
                header(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size_of_val(&from), source.adapterId, source.id);
            let mut to = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            to.header =
                header(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size_of_val(&to), target.adapterId, target.id);
            if DisplayConfigGetDeviceInfo(&mut from.header) != 0 || DisplayConfigGetDeviceInfo(&mut to.header) != 0 {
                continue;
            }
            let built_in = target.outputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                || target.outputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED;
            let mut name = text(&to.monitorFriendlyDeviceName);
            if name.is_empty() {
                name = if built_in { "Built-in display" } else { "Display" }.to_owned();
            }
            found.push(Connected { source: from.viewGdiDeviceName, key: key(&text(&to.monitorDevicePath)), name });
        }
        Ok(found)
    }
}

impl Monitors {
    /// Asks again which screen is connected where. Needed when that may have changed without moving anything.
    pub fn refresh(&mut self) {
        self.known.clear();
    }

    pub fn query(&mut self) -> Result<Vec<Display>> {
        let mut found: Vec<MONITORINFOEXW> = Vec::new();
        // SAFETY: Synchronous enumeration borrows a live and otherwise
        // untouched Vec until the last callback returns.
        unsafe {
            EnumDisplayMonitors(None, None, Some(monitor), LPARAM((&raw mut found) as isize)).ok()?;
        }
        let places: Vec<_> = found.iter().map(|info| (info.szDevice, info.monitorInfo.rcMonitor)).collect();
        if places != self.known {
            self.connected = connected().unwrap_or_else(|e| {
                crate::log!("display names: {e}");
                Vec::new()
            });
            self.known = places;
        }
        let mut result = Vec::new();
        for info in found {
            let id = self.names.iter().position(|name| name == &info.szDevice).unwrap_or_else(|| {
                self.names.push(info.szDevice);
                self.names.len() - 1
            });
            let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            // SAFETY: GetMonitorInfo populated szDevice, mode has its size.
            let ok = unsafe { EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) };
            let hz = if ok.as_bool() && mode.dmDisplayFrequency > 1 { mode.dmDisplayFrequency } else { 0 };
            let m = info.monitorInfo;
            // Copies of one picture on several screens count as the first of them.
            let screen = self.connected.iter().find(|c| c.source == info.szDevice);
            let key = screen.map(|c| c.key.clone()).filter(|key| !key.is_empty());
            let key = key.unwrap_or_else(|| text(&info.szDevice).trim_start_matches(r"\\.\").to_owned());
            let name = screen.map_or_else(|| "Display".to_owned(), |c| c.name.clone());
            result.push(Display { id, source: info.szDevice, key, name, bounds: m.rcMonitor, work: m.rcWork, hz });
        }
        result.sort_by_key(|m| m.id);
        if result.is_empty() {
            return Err(Error::new(windows::Win32::Foundation::E_FAIL, "no active monitors"));
        }
        Ok(result)
    }
}

unsafe extern "system" fn monitor(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of_val(&info) as u32;
    // SAFETY: MONITORINFO is the first member. data points to the Vec
    // exclusively borrowed for the duration of EnumDisplayMonitors.
    unsafe {
        if !GetMonitorInfoW(h, &mut info.monitorInfo).as_bool() {
            return BOOL(0);
        }
        (*(data.0 as *mut Vec<MONITORINFOEXW>)).push(info);
    }
    BOOL(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_paths_become_short_names() {
        let path = r"\\?\DISPLAY#DELA0B1#4&1f2e&0&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert_eq!(key(path), "DELA0B1#4&1f2e&0&UID4352");
        assert_eq!(key(""), "");
        assert_eq!(text(&[65, 66, 0, 67]), "AB");
    }

    #[test]
    fn detailed_millimetres_take_priority_over_rounded_centimetres() {
        let mut data = [0; 4096];
        assert_eq!(physical_size(&data), [0, 0]);
        data[21..23].copy_from_slice(&[60, 34]);
        assert_eq!(physical_size(&data), [600, 340]);
        data[54] = 1;
        data[66..69].copy_from_slice(&[86, 80, 0x21]);
        assert_eq!(physical_size(&data), [598, 336]);
        data[66..69].copy_from_slice(&[64, 194, 0x31]);
        assert_eq!(physical_size(&data), [600, 340]);
        data[21..23].fill(0);
        assert_eq!(physical_size(&data), [832, 450]);
    }
}
