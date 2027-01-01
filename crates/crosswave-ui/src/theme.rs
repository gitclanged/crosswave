//! Colours of the current Windows theme, named after the design tokens that Microsoft's own controls use.
use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        Graphics::Gdi::*,
        System::Registry::*,
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

/// A colour as `0xAARRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const CLEAR: Self = Self(0);

    pub fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(u32::from_be_bytes([255, r, g, b]))
    }

    pub fn channels(self) -> [f32; 4] {
        let [a, r, g, b] = self.0.to_be_bytes();
        [r, g, b, a].map(|v| f32::from(v) / 255.)
    }

    /// The same colour with its opacity multiplied.
    pub fn fade(self, opacity: f32) -> Self {
        let alpha = ((self.0 >> 24) as f32 * opacity).round() as u32;
        Self(alpha << 24 | self.0 & 0xffffff)
    }

    /// Blends towards `other`. A transparent end keeps the colour of the visible one, so a fade never turns grey.
    pub fn mix(self, other: Self, amount: f32) -> Self {
        if self == other || amount <= 0. {
            return self;
        }
        if amount >= 1. {
            return other;
        }
        let (a, b) = (self.0.to_be_bytes(), other.0.to_be_bytes());
        let weight = |color: [u8; 4], share: f32| f32::from(color[0]) * share;
        let (wa, wb) = (weight(a, 1. - amount), weight(b, amount));
        let total = (wa + wb).max(f32::EPSILON);
        let channel = |i: usize| ((f32::from(a[i]) * wa + f32::from(b[i]) * wb) / total).round() as u8;
        Self(u32::from_be_bytes([(wa + wb).round() as u8, channel(1), channel(2), channel(3)]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
    Contrast,
}

/// Fields are named after the WinUI resources, without the words `Color` and `Brush`.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub mode: Mode,
    /// Whether controls may move and fade ("Animation effects" in Windows).
    pub animate: bool,
    /// Size of text relative to the normal one ("Text size" in Windows).
    pub text_scale: f32,
    pub text: Color,
    pub text_secondary: Color,
    pub text_tertiary: Color,
    pub text_disabled: Color,
    pub on_accent: Color,
    pub on_accent_secondary: Color,
    pub on_accent_disabled: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_pressed: Color,
    pub accent_disabled: Color,
    /// Behind selected text.
    pub selection: Color,
    pub accent_text: Color,
    pub accent_text_hover: Color,
    pub accent_text_pressed: Color,
    pub control: Color,
    pub control_hover: Color,
    pub control_pressed: Color,
    pub control_disabled: Color,
    pub control_input: Color,
    pub control_strong: Color,
    pub control_strong_disabled: Color,
    pub control_solid: Color,
    pub subtle_hover: Color,
    pub subtle_pressed: Color,
    pub alt: Color,
    pub alt_hover: Color,
    pub alt_pressed: Color,
    pub stroke: Color,
    pub stroke_secondary: Color,
    pub stroke_on_accent: Color,
    pub stroke_on_accent_secondary: Color,
    pub stroke_strong: Color,
    pub stroke_strong_disabled: Color,
    pub card: Color,
    pub card_hover: Color,
    pub card_pressed: Color,
    pub card_stroke: Color,
    pub flyout: Color,
    pub flyout_stroke: Color,
    pub surface_stroke: Color,
    pub divider: Color,
    pub focus_outer: Color,
    pub focus_inner: Color,
    pub layer: Color,
    pub base: Color,
    pub dialog: Color,
    pub dialog_footer: Color,
    pub smoke: Color,
    pub critical: Color,
    pub critical_background: Color,
    pub success: Color,
    pub success_background: Color,
}

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const ACCENT: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent");
const ACCESSIBILITY: PCWSTR = w!(r"Software\Microsoft\Accessibility");

/// Shades of the accent colour from the lightest to the darkest, for a PC without a chosen colour.
const BLUE: [u32; 7] = [0x99ebff, 0x4cc2ff, 0x0091f8, 0x0078d4, 0x0067c0, 0x003e92, 0x001a68];

fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: The type filter guarantees one DWORD, which is what the buffer holds.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

/// The seven shades that Windows derives from the user's accent colour.
fn accent() -> [Color; 7] {
    let mut bytes = [0u8; 32];
    let mut size = bytes.len() as u32;
    // SAFETY: Windows writes at most `size` bytes into the local buffer.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            ACCENT,
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let mut shades = BLUE.map(|rgb| Color(0xff000000 | rgb));
    if status == ERROR_SUCCESS && size as usize >= shades.len() * 4 {
        for (shade, rgba) in shades.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *shade = Color::rgb(rgba[0], rgba[1], rgba[2]);
        }
    }
    shades
}

/// Whether the taskbar and its menus are dark, which can differ from the apps.
pub fn system_dark() -> bool {
    number(PERSONALIZE, w!("SystemUsesLightTheme")) == Some(0)
}

impl Theme {
    /// Reads what the user has chosen in the Windows settings.
    pub fn read() -> Self {
        let mut contrast = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        let mut animate = windows::core::BOOL(1);
        // SAFETY: Each buffer has the type that its query documents.
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                Some((&raw mut contrast).cast()),
                Default::default(),
            );
            let _ = SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut animate).cast()),
                Default::default(),
            );
        }
        // Development builds can show every theme without touching the settings of Windows.
        let forced = if cfg!(debug_assertions) { std::env::var("CROSSWAVE_THEME").ok() } else { None };
        let dark = number(PERSONALIZE, w!("AppsUseLightTheme")) == Some(0);
        let mut theme = match forced.as_deref() {
            Some("light") => Self::light(accent()),
            Some("dark") => Self::dark(accent()),
            Some("contrast") => Self::contrast(),
            _ if contrast.dwFlags.contains(HCF_HIGHCONTRASTON) => Self::contrast(),
            _ if dark => Self::dark(accent()),
            _ => Self::light(accent()),
        };
        theme.animate = animate.as_bool();
        theme.text_scale = number(ACCESSIBILITY, w!("TextScaleFactor")).unwrap_or(100).clamp(100, 225) as f32 / 100.;
        theme
    }

    pub fn is_dark(&self) -> bool {
        let [r, g, b, _] = self.base.channels();
        r * 0.299 + g * 0.587 + b * 0.114 < 0.5
    }

    pub fn light(accent: [Color; 7]) -> Self {
        let [_, _, _, _, dark1, dark2, dark3] = accent;
        Self {
            mode: Mode::Light,
            animate: true,
            text_scale: 1.,
            text: Color(0xe4000000),
            text_secondary: Color(0x9e000000),
            text_tertiary: Color(0x72000000),
            text_disabled: Color(0x5c000000),
            on_accent: Color(0xffffffff),
            on_accent_secondary: Color(0xb3ffffff),
            on_accent_disabled: Color(0xffffffff),
            accent: dark1,
            accent_hover: dark1.fade(0.9),
            accent_pressed: dark1.fade(0.8),
            accent_disabled: Color(0x37000000),
            selection: accent[3],
            accent_text: dark2,
            accent_text_hover: dark3,
            accent_text_pressed: dark1,
            control: Color(0xb3ffffff),
            control_hover: Color(0x80f9f9f9),
            control_pressed: Color(0x4df9f9f9),
            control_disabled: Color(0x4df9f9f9),
            control_input: Color(0xffffffff),
            control_strong: Color(0x72000000),
            control_strong_disabled: Color(0x51000000),
            control_solid: Color(0xffffffff),
            subtle_hover: Color(0x09000000),
            subtle_pressed: Color(0x06000000),
            alt: Color(0x06000000),
            alt_hover: Color(0x0f000000),
            alt_pressed: Color(0x18000000),
            stroke: Color(0x0f000000),
            stroke_secondary: Color(0x29000000),
            stroke_on_accent: Color(0x14ffffff),
            stroke_on_accent_secondary: Color(0x66000000),
            stroke_strong: Color(0x72000000),
            stroke_strong_disabled: Color(0x37000000),
            card: Color(0xb3ffffff),
            card_hover: Color(0x80f9f9f9),
            card_pressed: Color(0x4df9f9f9),
            card_stroke: Color(0x0f000000),
            flyout: Color(0xfff9f9f9),
            flyout_stroke: Color(0x0f000000),
            surface_stroke: Color(0x66757575),
            divider: Color(0x0f000000),
            focus_outer: Color(0xe4000000),
            focus_inner: Color(0xb3ffffff),
            layer: Color(0x80ffffff),
            base: Color(0xfff3f3f3),
            dialog: Color(0xffffffff),
            dialog_footer: Color(0xfff3f3f3),
            smoke: Color(0x4d000000),
            critical: Color(0xffc42b1c),
            critical_background: Color(0xfffde7e9),
            success: Color(0xff0f7b0f),
            success_background: Color(0xffdff6dd),
        }
    }

    pub fn dark(accent: [Color; 7]) -> Self {
        let [light3, light2, ..] = accent;
        Self {
            mode: Mode::Dark,
            animate: true,
            text_scale: 1.,
            text: Color(0xffffffff),
            text_secondary: Color(0xc5ffffff),
            text_tertiary: Color(0x87ffffff),
            text_disabled: Color(0x5dffffff),
            on_accent: Color(0xff000000),
            on_accent_secondary: Color(0x80000000),
            on_accent_disabled: Color(0x87ffffff),
            accent: light2,
            accent_hover: light2.fade(0.9),
            accent_pressed: light2.fade(0.8),
            accent_disabled: Color(0x28ffffff),
            selection: accent[3],
            accent_text: light3,
            accent_text_hover: light3,
            accent_text_pressed: light2,
            control: Color(0x0fffffff),
            control_hover: Color(0x15ffffff),
            control_pressed: Color(0x08ffffff),
            control_disabled: Color(0x0bffffff),
            control_input: Color(0xb31e1e1e),
            control_strong: Color(0x8bffffff),
            control_strong_disabled: Color(0x3fffffff),
            control_solid: Color(0xff454545),
            subtle_hover: Color(0x0fffffff),
            subtle_pressed: Color(0x0affffff),
            alt: Color(0x19000000),
            alt_hover: Color(0x0bffffff),
            alt_pressed: Color(0x12ffffff),
            stroke: Color(0x12ffffff),
            stroke_secondary: Color(0x18ffffff),
            stroke_on_accent: Color(0x14ffffff),
            stroke_on_accent_secondary: Color(0x23000000),
            stroke_strong: Color(0x8bffffff),
            stroke_strong_disabled: Color(0x28ffffff),
            card: Color(0x0dffffff),
            card_hover: Color(0x15ffffff),
            card_pressed: Color(0x08ffffff),
            card_stroke: Color(0x19000000),
            flyout: Color(0xff2c2c2c),
            flyout_stroke: Color(0x33000000),
            surface_stroke: Color(0x66757575),
            divider: Color(0x15ffffff),
            focus_outer: Color(0xffffffff),
            focus_inner: Color(0xb3000000),
            layer: Color(0x4c3a3a3a),
            base: Color(0xff202020),
            dialog: Color(0xff2b2b2b),
            dialog_footer: Color(0xff202020),
            smoke: Color(0x4d000000),
            critical: Color(0xffff99a4),
            critical_background: Color(0xff442726),
            success: Color(0xff6ccb5f),
            success_background: Color(0xff393d1b),
        }
    }

    /// Contrast themes: only the colours the user has chosen, each with its counterpart.
    pub(crate) fn contrast() -> Self {
        let system = |index| {
            // SAFETY: Plain value query.
            let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
            Color::rgb(r, g, b)
        };
        let window = system(COLOR_WINDOW);
        let text = system(COLOR_WINDOWTEXT);
        let highlight = system(COLOR_HIGHLIGHT);
        let on_highlight = system(COLOR_HIGHLIGHTTEXT);
        let gray = system(COLOR_GRAYTEXT);
        let button = system(COLOR_BTNFACE);
        let button_text = system(COLOR_BTNTEXT);
        let link = system(COLOR_HOTLIGHT);
        Self {
            mode: Mode::Contrast,
            animate: true,
            text_scale: 1.,
            text,
            text_secondary: text,
            text_tertiary: text,
            text_disabled: gray,
            on_accent: on_highlight,
            on_accent_secondary: on_highlight,
            on_accent_disabled: window,
            accent: highlight,
            accent_hover: highlight,
            accent_pressed: highlight,
            accent_disabled: gray,
            selection: highlight,
            accent_text: link,
            accent_text_hover: link,
            accent_text_pressed: link,
            control: button,
            control_hover: highlight,
            control_pressed: highlight,
            control_disabled: button,
            control_input: window,
            control_strong: button_text,
            control_strong_disabled: gray,
            control_solid: button,
            subtle_hover: highlight,
            subtle_pressed: highlight,
            alt: button,
            alt_hover: button,
            alt_pressed: button,
            stroke: button_text,
            stroke_secondary: button_text,
            stroke_on_accent: button_text,
            stroke_on_accent_secondary: button_text,
            stroke_strong: button_text,
            stroke_strong_disabled: gray,
            card: window,
            card_hover: window,
            card_pressed: window,
            card_stroke: text,
            flyout: window,
            flyout_stroke: text,
            surface_stroke: text,
            divider: text,
            focus_outer: text,
            focus_inner: window,
            layer: window,
            base: window,
            dialog: window,
            dialog_footer: window,
            smoke: Color(0x4d000000),
            critical: text,
            critical_background: window,
            success: text,
            success_background: window,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_blend_without_turning_grey() {
        let blue = Color(0xff0067c0);
        assert_eq!(Color::CLEAR.mix(blue, 0.5), Color(0x800067c0));
        assert_eq!(blue.mix(Color(0xffffffff), 1.), Color(0xffffffff));
        assert_eq!(blue.mix(Color(0xff000000), 0.5), Color(0xff003460));
        assert_eq!(blue.fade(0.5), Color(0x800067c0));
    }

    #[test]
    fn modes_follow_their_background() {
        let accent = BLUE.map(|c| Color(0xff000000 | c));
        assert!(!Theme::light(accent).is_dark());
        assert!(Theme::dark(accent).is_dark());
    }
}
