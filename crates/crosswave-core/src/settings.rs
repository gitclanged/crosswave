//! The single source of truth for everything a user can change.
//!
//! One table generates the [`Settings`] struct, its defaults, text (de)serialisation and [`DESCRIPTORS`]. The native
//! settings window, the configuration file and Wallpaper Engine's `project.json` are all built from `DESCRIPTORS`,
//! so adding a setting here adds it everywhere.

use std::fmt::Write as _;

/// An RGB colour with components in `0.0..=1.0`, as displayed (gamma-encoded, like the console's own colours).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub [f32; 3]);

impl Rgb {
    pub const WHITE: Self = Self([1.0; 3]);

    /// Builds a colour from `0xrrggbb`.
    pub const fn hex(value: u32) -> Self {
        Self([
            ((value >> 16) & 0xff) as f32 / 255.0,
            ((value >> 8) & 0xff) as f32 / 255.0,
            (value & 0xff) as f32 / 255.0,
        ])
    }

    /// Parses `#rrggbb` or three space-separated numbers in `0..=1` (Wallpaper Engine's format).
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(hex) = text.strip_prefix('#') {
            if hex.len() != 6 || !hex.is_ascii() {
                return None;
            }
            return u32::from_str_radix(hex, 16).ok().map(Self::hex);
        }
        let mut parts = text.split_ascii_whitespace().map(str::parse::<f32>);
        let mut next = || parts.next()?.ok().filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0));
        let rgb = [next()?, next()?, next()?];
        parts.next().is_none().then_some(Self(rgb))
    }

    pub fn to_hex(self) -> String {
        let [r, g, b] = self.0.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

/// How a setting is edited, with its limits and default.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Toggle {
        default: bool,
    },
    Slider {
        default: f32,
        min: f32,
        max: f32,
        step: f32,
    },
    Color {
        default: Rgb,
    },
    /// `options` are `(value, label)` pairs; `default` is an index into them.
    Choice {
        default: usize,
        options: &'static [(&'static str, &'static str)],
    },
}

/// Which front ends offer a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Everywhere,
    /// The standalone apps (Wallpaper Engine has its own equivalent).
    AppOnly,
    /// Everywhere but on phones.
    DesktopOnly,
    /// Only the Windows app.
    WindowsOnly,
    /// Only Wallpaper Engine.
    EngineOnly,
}

impl Scope {
    /// The scope as the front ends on a PC see it. They do not need to know about phones.
    const fn desktop(self) -> Self {
        match self {
            Self::WindowsOnly => Self::AppOnly,
            Self::DesktopOnly => Self::Everywhere,
            other => other,
        }
    }

    const fn android(self, label: &'static str, help: &'static str) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Everywhere | Self::AppOnly => Some((label, help)),
            Self::DesktopOnly | Self::EngineOnly | Self::WindowsOnly => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Descriptor {
    pub key: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub kind: Kind,
    pub scope: Scope,
    /// Label and help on Android, or absent for desktop-only controls.
    pub android: Option<(&'static str, &'static str)>,
    /// The setting only matters when another one has this value, or one of several with `|` between them.
    pub visible_if: Option<(&'static str, &'static str)>,
}

impl Descriptor {
    /// The original heading supplies both the INI section name and Wallpaper Engine's group keys.
    pub fn stored_group(&self) -> &'static str {
        match self.group {
            "Colors" => "Colours",
            group => group,
        }
    }
}

/// Whether a setting has the value that `visible_if` asks for.
pub fn fits(expected: &str, value: &str) -> bool {
    expected.split('|').any(|one| one == value)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetError {
    UnknownKey,
    InvalidValue,
}

impl std::fmt::Display for SetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnknownKey => "unknown setting",
            Self::InvalidValue => "invalid value",
        })
    }
}

impl std::error::Error for SetError {}

trait Field: Sized {
    fn parse(text: &str, kind: &Kind) -> Option<Self>;
    fn print(&self, kind: &Kind) -> String;
}

impl Field for bool {
    fn parse(text: &str, _: &Kind) -> Option<Self> {
        match text.trim() {
            "true" | "1" | "on" => Some(true),
            "false" | "0" | "off" => Some(false),
            _ => None,
        }
    }
    fn print(&self, _: &Kind) -> String {
        self.to_string()
    }
}

impl Field for f32 {
    fn parse(text: &str, kind: &Kind) -> Option<Self> {
        let value = text.trim().parse::<f32>().ok().filter(|v| v.is_finite())?;
        Some(match *kind {
            Kind::Slider { min, max, .. } => value.clamp(min, max),
            _ => value,
        })
    }
    fn print(&self, _: &Kind) -> String {
        self.to_string()
    }
}

impl Field for Rgb {
    fn parse(text: &str, _: &Kind) -> Option<Self> {
        Rgb::parse(text)
    }
    fn print(&self, _: &Kind) -> String {
        self.to_hex()
    }
}

/// Index of the selected option.
impl Field for usize {
    fn parse(text: &str, kind: &Kind) -> Option<Self> {
        match *kind {
            Kind::Choice { options, .. } => options.iter().position(|(value, _)| *value == text.trim()),
            _ => None,
        }
    }
    fn print(&self, kind: &Kind) -> String {
        match *kind {
            Kind::Choice { options, default } => options.get(*self).unwrap_or(&options[default]).0.to_owned(),
            _ => String::new(),
        }
    }
}

macro_rules! kind {
    (bool, $default:expr) => {
        Kind::Toggle { default: $default }
    };
    (f32, $default:expr, $min:expr, $max:expr, $step:expr) => {
        Kind::Slider { default: $default, min: $min, max: $max, step: $step }
    };
    (Rgb, $default:expr) => {
        Kind::Color { default: $default }
    };
    (usize, $default:expr, $options:expr) => {
        Kind::Choice { default: $default, options: $options }
    };
}

macro_rules! settings {
    ($( $group:literal { $(
        $key:ident : $ty:ident ( $default:expr $(, $arg:expr)* ) $scope:ident $label:literal, $help:literal
        $(, if $dep:literal == $dep_value:literal)? $(, android $phone:literal, $hint:literal)? ;
    )* } )*) => {
        /// Current value of every setting.
        #[derive(Clone, Debug, PartialEq)]
        pub struct Settings { $($( #[doc = $help] pub $key: $ty, )*)* }

        impl Default for Settings {
            fn default() -> Self { Self::DEFAULT }
        }

        /// Every setting, in display order.
        pub const DESCRIPTORS: &[Descriptor] = &[ $($( Descriptor {
            key: stringify!($key), group: $group, label: $label, help: $help,
            kind: kind!($ty, $default $(, $arg)*), scope: Scope::$scope.desktop(),
            android: settings!(@android $scope $label $help $($phone $hint)?),
            visible_if: settings!(@dep $($dep, $dep_value)?),
        }, )*)* ];

        impl Settings {
            pub const DEFAULT: Self = Self { $($( $key: $default, )*)* };

            /// A display's music choices, with everything else taken from the shared settings.
            pub fn with_music_from(&self, display: &Self) -> Self {
                let mut settings = self.clone();
                $($( if music_key(stringify!($key)) { settings.$key = display.$key; } )*)*
                settings
            }

            pub fn same_music(&self, other: &Self) -> bool {
                true $($( && (!music_key(stringify!($key)) || self.$key == other.$key) )*)*
            }

            /// Sets one value from text. Out-of-range numbers are clamped.
            pub fn set(&mut self, key: &str, text: &str) -> Result<(), SetError> {
                match key {
                    $($( stringify!($key) => {
                        let kind = kind!($ty, $default $(, $arg)*);
                        self.$key = <$ty as Field>::parse(text, &kind).ok_or(SetError::InvalidValue)?;
                        Ok(())
                    } )*)*
                    _ => Err(SetError::UnknownKey),
                }
            }

            /// Returns one value as text that [`Settings::set`] accepts.
            pub fn get(&self, key: &str) -> Option<String> {
                match key {
                    $($( stringify!($key) => Some(Field::print(&self.$key, &kind!($ty, $default $(, $arg)*))), )*)*
                    _ => None,
                }
            }
        }
    };
    (@dep) => { None };
    (@dep $key:literal, $value:literal) => { Some(($key, $value)) };
    (@android $scope:ident $label:literal $help:literal) => { Scope::$scope.android($label, $help) };
    (@android $scope:ident $label:literal $help:literal $phone:literal $hint:literal) => {
        Scope::$scope.android($phone, $hint)
    };
}

const COLOR_MODES: &[(&str, &str)] = &[("month", "PS3 color of the month"), ("custom", "My own colors")];
const MONTHS: &[(&str, &str)] = &[
    ("auto", "Follow the calendar"),
    ("1", "January"),
    ("2", "February"),
    ("3", "March"),
    ("4", "April"),
    ("5", "May"),
    ("6", "June"),
    ("7", "July"),
    ("8", "August"),
    ("9", "September"),
    ("10", "October"),
    ("11", "November"),
    ("12", "December"),
];
const TIMES: &[(&str, &str)] =
    &[("auto", "Follow the clock"), ("dawn", "Dawn"), ("day", "Day"), ("dusk", "Dusk"), ("night", "Night")];

/// The order matters to [`Settings::suspends`].
const SUSPENDS: &[(&str, &str)] =
    &[("never", "Never"), ("games", "While a game is open"), ("all", "Also for other full-screen programs")];
/// The order matters to the presets in `built_in.rs`.
const MUSIC_MODES: &[(&str, &str)] = &[
    ("auto", "Auto"),
    ("pulse", "Gentle pulse"),
    ("silk", "Silk"),
    ("lights", "Northern lights"),
    ("stardust", "Stardust"),
    ("oscilloscope", "Oscilloscope"),
    ("skyline", "Skyline"),
    ("embers", "Embers"),
    ("choir", "Choir"),
    ("echoes", "Echoes"),
    ("carousel", "Carousel"),
    ("subwoofer", "Subwoofer"),
    ("ultraviolet", "Ultraviolet"),
    ("supernova", "Supernova"),
    ("manual", "My own settings"),
];
/// The last of them: every setting of the visualizer counts.
pub const MUSIC_MANUAL: usize = MUSIC_MODES.len() - 1;
/// The order matters to [`Follow`](crate::trace::Follow).
const MUSIC_FORMS: &[(&str, &str)] =
    &[("wave", "Normal wave"), ("waveform", "Waveform"), ("spectrum", "Spectrum"), ("voices", "Three voices")];
const MUSIC_RIPPLE_WAYS: &[(&str, &str)] =
    &[("right", "Left to right"), ("left", "Right to left"), ("out", "From the middle")];
/// The order matters to the colours of `crosswave-scene`.
const MUSIC_SHAPES: &[(&str, &str)] =
    &[("auto", "Auto"), ("clouds", "Clouds"), ("swirl", "Swirl"), ("wave", "From the wave"), ("bands", "Bands")];
const MUSIC_SOURCES: &[(&str, &str)] = &[("music", "The music"), ("cover", "Album art"), ("own", "My own colors")];
/// The order matters to the director and the afterglow of `crosswave-scene`, like that of the movements below.
const MUSIC_COLORS: &[(&str, &str)] = &[
    ("background", "Like the background"),
    ("drift", "Cyan to rose"),
    ("embers", "Embers"),
    ("ice", "Ice"),
    ("violet", "Ultraviolet"),
    ("rainbow", "Rainbow"),
];
const MUSIC_FLOWS: &[(&str, &str)] = &[
    ("auto", "Changes with the music"),
    ("aurora", "Aurora"),
    ("rise", "Rising"),
    ("bloom", "Bloom"),
    ("wings", "Wings"),
    ("spin", "Spin"),
];
const MUSIC_RIBBON_FORMS: &[(&str, &str)] =
    &[("wave", "Like the wave"), ("smooth", "Smooth"), ("sound", "Form of the sound")];
/// The order matters to [`Range`](crate::trace::Range).
const MUSIC_RANGES: &[(&str, &str)] = &[
    ("all", "Everything"),
    ("bass", "Bass and drums"),
    ("middle", "Voices and melody"),
    ("high", "High notes"),
    ("auto", "Auto"),
];
const ROTATIONS: &[(&str, &str)] = &[
    ("0", "Not rotated"),
    ("90", "Quarter turn clockwise"),
    ("180", "Upside down"),
    ("270", "Quarter turn counterclockwise"),
];

/// Choices a display can make without needing a separate simulation, in settings window order.
pub const PICTURE: &[&str] = &[
    "rotation",
    "wave_scale",
    "tall_fill",
    "wave_tilt",
    "wave_position",
    "wave_offset",
    "brightness",
    "hue_shift",
    "wave_brightness",
    "glare",
    "sparkles_enabled",
    "sparkle_count",
    "sparkle_size",
    "render_scale",
    "limit_frame_rate",
    "frame_rate",
];

impl Settings {
    /// Whether the extra ribbons of the visualizer take the form of the sound.
    pub fn ribbons_sound(&self) -> bool {
        match self.music_ribbon_form {
            0 => self.music_form != 0,
            form => form == 2,
        }
    }
}

pub(crate) const fn music_key(key: &str) -> bool {
    matches!(key.as_bytes().first_chunk(), Some(b"music_"))
}

/// These only belong in a display section. They never change the picture of a separate screen.
pub const fn alignment_key(key: &str) -> bool {
    matches!(key.as_bytes().first_chunk(), Some(b"desk_"))
}

/// Music choices may also differ. Keep their order and membership tied to the table.
pub const PER_DISPLAY: &[&str] = {
    const KEYS: ([&str; DESCRIPTORS.len()], usize) = {
        let mut keys = [""; DESCRIPTORS.len()];
        let mut count = PICTURE.len();
        keys.split_at_mut(count).0.copy_from_slice(PICTURE);
        let mut i = 0;
        while i < DESCRIPTORS.len() {
            let key = DESCRIPTORS[i].key;
            if music_key(key) || alignment_key(key) {
                keys[count] = key;
                count += 1;
            }
            i += 1;
        }
        (keys, count)
    };
    KEYS.0.split_at(KEYS.1).0
};

const OFFSET_LIMIT: f32 = 10_000.;
const MIN_SCALE: f32 = 0.25;
const MAX_SCALE: f32 = 4.;
const MAX_DELAY: f32 = 100.;

settings! {
    "Colors" {
        color_mode: usize(0, COLOR_MODES) Everywhere "Colors",
            "Use the PS3's monthly colors or pick your own.";
        month: usize(0, MONTHS) Everywhere "Month",
            "The PS3 changes color every month. Pick one to keep it. It still looks different at night, unless you set Time of day.", if "color_mode" == "month";
        time_of_day: usize(0, TIMES) Everywhere "Time of day",
            "The PS3 gets darker at night and warmer at dawn and dusk.";
        color_top: Rgb(Rgb::hex(0x0b3d91)) Everywhere "Top color",
            "Background color at the top of the screen.", if "color_mode" == "custom";
        color_bottom: Rgb(Rgb::hex(0x5cb4e9)) Everywhere "Bottom color",
            "Background color at the bottom of the screen.", if "color_mode" == "custom";
        color_night: bool(false) Everywhere "Other colors at night",
            "Two more colors from about 6 in the evening to 6 in the morning, when Time of day follows the clock.", if "color_mode" == "custom";
        color_night_top: Rgb(Rgb::hex(0x04060f)) Everywhere "Top color at night",
            "Background color at the top of the screen at night.", if "color_night" == "true";
        color_night_bottom: Rgb(Rgb::hex(0x1d2b5c)) Everywhere "Bottom color at night",
            "Background color at the bottom of the screen at night.", if "color_night" == "true";
        hue_shift: f32(0.0, -180.0, 180.0, 1.0) Everywhere "Hue shift",
            "Rotates the background colors, in degrees.";
        hue_cycle: f32(0.0, 0.0, 60.0, 0.5) Everywhere "Color cycle",
            "Turns through all colors, in degrees per second. 0 is off, 6 takes a minute.";
        saturation: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Saturation",
            "0 is grayscale, 1 is the original.";
        brightness: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Background brightness",
            "1 is the original.";
    }
    "Wave" {
        wave_enabled: bool(true) Everywhere "Show the wave", "Draws the silk-like ribbon.";
        wave_speed: f32(1.0, 0.0, 5.0, 0.05) Everywhere "Speed", "How fast the wave moves. 1 is the original.";
        wave_height: f32(1.0, 0.0, 3.0, 0.05) Everywhere "Height", "How far the wave swings up and down. 1 is the original.";
        wave_thickness: f32(1.0, 0.1, 4.0, 0.05) Everywhere "Thickness", "How far the folds spread apart. 1 is the original.";
        wave_brightness: f32(1.0, 0.0, 4.0, 0.05) Everywhere "Brightness", "Overall brightness of the ribbon.";
        wave_edge_glow: f32(1.0, 0.0, 4.0, 0.05) Everywhere "Edge glow", "Strength of the thin bright lines along the folds.";
        wave_color: Rgb(Rgb::WHITE) Everywhere "Color", "Tint of the ribbon. White is the original.";
        wave_position: f32(0.0, -1.0, 1.0, 0.01) Everywhere "Vertical position", "Moves the wave down (negative) or up.";
        wave_offset: f32(0.0, -1.0, 1.0, 0.01) Everywhere "Horizontal position", "Moves the wave left (negative) or right.";
        wave_scale: f32(1.0, 0.25, 4.0, 0.05) Everywhere "Size", "Zooms the wave and the sparkles.";
        tall_fill: f32(0.0, 0.0, 1.0, 0.05) Everywhere "Fill tall screens",
            "Shows more of the wave and lets it swing higher on screens narrower than 16:9. 0 keeps the original view.";
        wave_twist: f32(0.0, 0.0, 2.0, 0.05) Everywhere "Twist",
            "Turns the wave around its own length so it folds and loops. 0 is the original.";
        wave_tilt: f32(0.0, -180.0, 180.0, 1.0) Everywhere "Tilt", "Rotates the wave, in degrees.";
    }
    "Sparkles" {
        sparkles_enabled: bool(true) Everywhere "Show sparkles", "Draws the floating dust around the wave.";
        sparkle_count: f32(1.0, 0.0, 5.0, 0.01) Everywhere "Amount", "How many sparkles there are. 1 is the original, 0.01 leaves about twenty.";
        sparkle_size: f32(1.0, 0.25, 12.0, 0.05) Everywhere "Size", "1 is the original.";
        sparkle_variety: f32(0.0, 0.0, 1.0, 0.05) Everywhere "Size variety", "Mixes many small sparkles with a few large ones. 0 is the original.";
        sparkle_spread: f32(1.0, 0.0, 10.0, 0.05) Everywhere "Spread", "How far sparkles scatter from the wave. 0 keeps them on it, 1 is the original.";
        sparkle_drift: f32(0.0, -1.0, 1.0, 0.05) Everywhere "Drift", "Lets sparkles fall like snow (negative) or rise like embers.";
        sparkle_brightness: f32(1.0, 0.0, 4.0, 0.05) Everywhere "Brightness", "1 is the original.";
        sparkle_speed: f32(1.0, 0.0, 4.0, 0.05) Everywhere "Speed", "How fast sparkles drift and twinkle.";
        sparkle_color: Rgb(Rgb::WHITE) Everywhere "Color", "Tint of the sparkles. White is the original.";
    }
    "Effects" {
        rotation: usize(0, ROTATIONS) DesktopOnly "Rotation", "Turns the whole picture, for displays that stand on their side or hang upside down.";
        glare: f32(1.0, 0.0, 3.0, 0.05) Everywhere "Glow", "Soft glow around bright areas. 1 is the original.";
        boot_intro: bool(false) Everywhere "Play the start-up fade", "Fades in from black like the console does when it starts.";
    }
    "Music" {
        music_enabled: bool(false) Everywhere "React to music",
            "Follows sound playing on your PC. No microphone is used and no audio is saved.",
            android "React to music",
            "Follows the sound your phone plays. Android calls this access the microphone permission, but Crosswave never uses the microphone and saves no sound.";
        music_mode: usize(0, MUSIC_MODES) Everywhere "Visualizer",
            "Auto keeps changing to suit the music. Each preset keeps one look.", if "music_enabled" == "true";
        music_strength: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Strength",
            "How strongly the whole picture reacts to sound.", if "music_enabled" == "true";
        music_dynamics: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Loud and quiet",
            "How much calmer quiet music looks than loud music. 0 treats all music alike.", if "music_mode" == "auto|manual";
        music_ripples: f32(1.0, 0.0, 3.0, 0.05) Everywhere "Beat ripples",
            "How strongly each beat ripples through the wave. 0 turns it off.", if "music_mode" == "auto|manual";
        music_ripple_way: usize(0, MUSIC_RIPPLE_WAYS) Everywhere "Ripple direction",
            "Which way the ripples and riffs travel.", if "music_mode" == "auto|manual";
        music_riffs: f32(1.0, 0.0, 3.0, 0.05) Everywhere "Riffs",
            "How strongly guitar riffs and melodies run through the wave. 0 turns it off.", if "music_mode" == "auto|manual";
        music_spin: f32(1.0, 0.0, 3.0, 0.05) Everywhere "Spin speed",
            "How fast the wave turns when a look makes it spin. Loud and quick music still turns it faster. 0 stops it.", if "music_mode" == "auto|manual";
        music_colors: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Music colors",
            "How far chords, drops and mood change the colors of the whole picture. Your own return after the music. At 0, Auto still shifts them a little.", if "music_mode" == "auto|manual";
        music_color_source: usize(0, MUSIC_SOURCES) Everywhere "Colors come from",
            "If the player shares no album art, the music sets the colors. Choose My own colors to keep the ones you set under Colors.", if "music_enabled" == "true",
            android "Colors come from",
            "Android shares album art only with apps that have notification access. Without album art, the music sets the colors. Choose My own colors to keep the ones you set under Colors.";
        music_color_shape: usize(0, MUSIC_SHAPES) Everywhere "Color shape",
            "How the colors spread. Clouds swell with the bass and drift with the melody. Auto takes turns between Clouds and From the wave.", if "music_mode" == "auto|manual";
        music_darkness: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Dark moments",
            "How dark the background gets in quiet passages and before a drop. 0 keeps it as bright as usual.", if "music_mode" == "auto|manual";
        music_settle: f32(2.0, 0.2, 10.0, 0.1) Everywhere "Settling time",
            "Seconds until the wave and the colors are back to normal after the music.", if "music_mode" == "auto|manual";
        music_form: usize(1, MUSIC_FORMS) Everywhere "Wave shape",
            "What the wave turns into while music plays. It turns back when the music gets quiet or stops.", if "music_mode" == "manual";
        music_flow: usize(0, MUSIC_FLOWS) Everywhere "Movement",
            "How the wave's light floats away. With Spin, the whole wave turns.", if "music_mode" == "manual";
        music_wave: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Wave movement",
            "How far sound moves the wave.", if "music_mode" == "manual";
        music_wave_range: usize(0, MUSIC_RANGES) Everywhere "Wave listens to",
            "The part of the music that moves the wave. Auto picks the one that leads the song.", if "music_mode" == "manual";
        music_ribbons: f32(2.0, 0.0, 4.0, 1.0) Everywhere "Extra ribbons",
            "How many ribbons beats may throw off the wave. They float behind it for a while.", if "music_mode" == "manual";
        music_ribbon_form: usize(0, MUSIC_RIBBON_FORMS) Everywhere "Extra ribbon shape",
            "Whether the extra ribbons are smooth or take the form of the sound.", if "music_mode" == "manual";
        music_afterglow: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Afterglow",
            "Light that the wave leaves behind. It floats away, and every beat pushes it.", if "music_mode" == "manual";
        music_afterglow_colors: usize(0, MUSIC_COLORS) Everywhere "Afterglow colors",
            "The colors of the light that the wave leaves behind.", if "music_mode" == "manual";
        music_light: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Light pulse",
            "How much the wave, background and glow brighten with the beat.", if "music_mode" == "manual";
        music_color_range: usize(0, MUSIC_RANGES) Everywhere "Light and colors listen to",
            "The part of the music that drives the light pulse and the music colors. Auto picks one that is free.", if "music_mode" == "manual";
        music_shimmer: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Shimmer",
            "Colors like mother-of-pearl that high notes play over the folds.", if "music_mode" == "manual";
        music_sparkles: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Sparkle bursts",
            "How much sparkles flare on beats and high notes.", if "music_mode" == "manual";
        music_births: f32(1.0, 0.0, 3.0, 0.05) Everywhere "Sparkle spawning",
            "How many extra sparkles the music throws off the wave.", if "music_mode" == "manual";
        music_sizes: f32(1.0, 0.0, 3.0, 0.05) Everywhere "Sparkle size",
            "How much sparkles grow, and how different their sizes get, with loud music and beats.", if "music_mode" == "manual";
        music_spread: f32(1.0, 0.0, 3.0, 0.05) Everywhere "Sparkle spread",
            "How far loud music and beats scatter the sparkles. They gather again in quiet parts.", if "music_mode" == "manual";
        music_speed: f32(1.0, 0.0, 3.0, 0.05) Everywhere "Sparkle speed",
            "How much faster sparkles fly with loud music and beats.", if "music_mode" == "manual";
        music_dance: f32(1.0, 0.0, 2.0, 0.05) Everywhere "Sparkle dance",
            "How far sparkles bounce with the shape of the sound.", if "music_mode" == "manual";
        music_sparkle_range: usize(0, MUSIC_RANGES) Everywhere "Sparkles listen to",
            "The part of the music that moves the sparkles. Auto picks one that the wave leaves free.", if "music_mode" == "manual";
        music_smoothness: f32(0.5, 0.0, 1.0, 0.05) Everywhere "Smoothness",
            "Lower for crisp beats, higher for soft swells.", if "music_mode" == "manual";
    }
    "Performance" {
        limit_frame_rate: bool(false) AppOnly "Limit the frame rate",
            "Without a limit, the wave is drawn as often as your display shows a new picture. A limit saves power.";
        frame_rate: f32(60.0, 1.0, 1000.0, 1.0) AppOnly "Most frames per second",
            "60 is the rate of the PS3.", if "limit_frame_rate" == "true";
        calm_frame_rate: bool(true) AppOnly "Save power without music",
            "While no music moves the wave, displays with 240 Hz or more show about 120 frames per second. Off shows all of them.",
            android "Save power without music",
            "While no music moves the wave, it is drawn about 60 times per second. Off draws it as often as your display shows a new picture.";
        follow_engine_limit: bool(false) EngineOnly "Use Wallpaper Engine's frame limit",
            "Without it, the wave is drawn as often as your display shows a new picture.";
        render_scale: f32(1.0, 0.25, 4.0, 0.05) Everywhere "Resolution",
            "1 is the full resolution of your display. More makes the ribbon finer but needs much more graphics memory, less saves power.";
        suspend_while_gaming: usize(1, SUSPENDS) WindowsOnly "Suspend while gaming",
            "Takes the wallpaper off all displays and frees the graphics card, the memory and the sound. It comes back when the game is closed.";
        pause_when_covered: bool(true) WindowsOnly "Pause when covered", "Stops drawing while a window covers the desktop.";
        pause_on_battery: bool(false) AppOnly "Pause on battery", "Stops the animation while the PC runs on battery.",
            android "Pause in battery saver", "Hold one picture while Android’s battery saver is on.";
    }
    "Displays" {
        seamless: bool(false) WindowsOnly "One picture across displays",
            "Uses the shared settings. Your separate picture, music and frame rate choices return when you switch this off.";
        desk_x: f32(0.0, -OFFSET_LIMIT, OFFSET_LIMIT, 1.0) WindowsOnly "Across", "Change in the center of the display in millimeters to the right.";
        desk_y: f32(0.0, -OFFSET_LIMIT, OFFSET_LIMIT, 1.0) WindowsOnly "Down", "Change in the center of the display in millimeters down.";
        desk_scale: f32(1.0, MIN_SCALE, MAX_SCALE, 0.001) WindowsOnly "Scale", "Pixels per millimeter as a multiple of the estimate.";
        desk_delay: f32(0.0, 0.0, MAX_DELAY, 1.0) WindowsOnly "Delay (ms)", "Hold back a faster display by this many milliseconds.";
    }
}

impl Settings {
    /// Apply the very same limits to pointer and keyboard edits as to hand-edited display sections.
    pub fn constrain_alignment(&mut self) {
        self.desk_x = self.desk_x.clamp(-OFFSET_LIMIT, OFFSET_LIMIT);
        self.desk_y = self.desk_y.clamp(-OFFSET_LIMIT, OFFSET_LIMIT);
        self.desk_scale = self.desk_scale.clamp(MIN_SCALE, MAX_SCALE);
        self.desk_delay = self.desk_delay.clamp(0., MAX_DELAY);
    }

    /// Calendar month to show, or `None` to follow the calendar.
    pub fn fixed_month(&self) -> Option<u32> {
        (self.month > 0).then_some(self.month as u32)
    }

    /// Fixed hour of the day for the chosen time of day, or `None` to follow the clock.
    pub fn fixed_hour(&self) -> Option<f32> {
        // Hours at which the console shows one of its four looks without blending in a neighbour.
        match TIMES.get(self.time_of_day)?.0 {
            "dawn" => Some(6.0),
            "day" => Some(12.0),
            "dusk" => Some(18.0),
            "night" => Some(0.0),
            _ => None,
        }
    }

    /// Quarter turns clockwise.
    pub fn quarter_turns(&self) -> u32 {
        self.rotation as u32 % 4
    }

    /// The phone's square crop gives way to the shared view. The scene uses the same
    /// scale to budget the rows of the wave texture on all platforms.
    pub fn portrait_scale(&self, width: u32, height: u32) -> f32 {
        let square = width.max(1).min(height.max(1)) as f32 / height.max(1) as f32;
        square + (1.0 - square) * self.tall_fill
    }

    pub fn custom_colors(&self) -> bool {
        self.color_mode == 1
    }

    pub fn use_cover(&self) -> bool {
        self.music_enabled && self.music_color_source == 1 && self.music_strength > 0.0
    }

    /// Whether the picture keeps the colours that the user has set, whatever plays.
    pub fn keeps_colors(&self) -> bool {
        self.music_color_source == 2
    }

    /// Whether music changes the colours of the whole picture.
    pub fn music_may_color(&self) -> bool {
        self.music_enabled && self.music_colors > 0.0 && self.music_strength > 0.0 && !self.keeps_colors()
    }

    /// How much faster than the console's wave anything moves across the picture while nothing plays. The numbers are
    /// measured: 99 % of the wave and of the sparkles are slower than this.
    pub fn pace(&self) -> f32 {
        let wave = self.wave_speed * self.wave_height.max(0.5 * self.wave_thickness).max(1.0);
        let sparkles = self.sparkle_speed * (0.7 * self.sparkle_spread + 1.6 * self.sparkle_drift.abs());
        let shown = |shown: bool, pace: f32| if shown { pace } else { 0.0 };
        shown(self.wave_enabled, wave).max(shown(self.sparkles_enabled, sparkles)) * self.wave_scale.max(1.0)
    }

    pub fn suspends(&self) -> bool {
        self.suspend_while_gaming > 0
    }

    /// Whether full-screen programs count as well that nobody knows as games.
    pub fn suspends_for_all(&self) -> bool {
        self.suspend_while_gaming == 2
    }

    /// The most images per second, or `None` for as many as the display shows.
    pub fn frame_rate_cap(&self) -> Option<u32> {
        self.limit_frame_rate.then_some(self.frame_rate.round().max(1.0) as u32)
    }

    /// Reads `key = value` lines. Unknown keys and bad values are reported but never fatal, so a hand-edited or
    /// newer file still loads.
    pub fn from_text(text: &str) -> (Self, Vec<String>) {
        let mut settings = Self::default();
        let mut problems = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let line = line.trim().trim_start_matches('\u{feff}');
            if line.is_empty()
                || line.starts_with("//")
                || line.starts_with(';')
                || line.starts_with('[')
                || line.starts_with("# ")
            {
                continue;
            }
            let result = match line.split_once('=') {
                Some((key, _)) if alignment_key(key.trim()) => {
                    Err(format!("{} belongs in a display section", key.trim()))
                }
                Some((key, value)) => {
                    settings.set(key.trim(), value.trim()).map_err(|e| format!("{e}: {}", key.trim()))
                }
                None => Err("expected `key = value`".to_owned()),
            };
            if let Err(problem) = result {
                problems.push(format!("line {}: {problem}", number + 1));
            }
        }
        (settings, problems)
    }

    /// Writes every setting with its explanation; [`Settings::from_text`] reads it back.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let mut group = "";
        for d in DESCRIPTORS.iter().filter(|d| d.scope != Scope::EngineOnly && !alignment_key(d.key)) {
            if d.stored_group() != group {
                group = d.stored_group();
                let _ = writeln!(out, "{}[{group}]", if out.is_empty() { "" } else { "\n" });
            }
            let range = match d.kind {
                Kind::Toggle { .. } => "true or false".to_owned(),
                Kind::Slider { min, max, default, .. } => format!("{min} to {max}, default {default}"),
                Kind::Color { default } => format!("#rrggbb, default {}", default.to_hex()),
                Kind::Choice { options, .. } => options.iter().map(|(v, _)| *v).collect::<Vec<_>>().join(", "),
            };
            let _ = write!(out, "# {} ({range})\n{} = {}\n", d.help, d.key, self.get(d.key).unwrap_or_default());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_is_next_to_size_on_each_platform_and_per_display() {
        let at = DESCRIPTORS.iter().position(|d| d.key == "tall_fill").unwrap();
        let fill = &DESCRIPTORS[at];
        assert_eq!(fill.group, "Wave");
        assert_eq!(fill.scope, Scope::Everywhere);
        assert_eq!(fill.android, Some((fill.label, fill.help)));
        assert_eq!(DESCRIPTORS[at - 1].key, "wave_scale");
        let twist = &DESCRIPTORS[at + 1];
        assert_eq!(twist.key, "wave_twist");
        assert_eq!(twist.group, "Wave");
        assert_eq!(twist.scope, Scope::Everywhere);
        assert_eq!(twist.android, Some((twist.label, twist.help)));
        assert_eq!(Settings::default().wave_twist, 0.);
        assert_eq!(DESCRIPTORS[at + 2].key, "wave_tilt");
        assert!(PICTURE.windows(2).any(|keys| keys == ["wave_scale", fill.key]));
    }

    #[test]
    fn phone_scope_preserves_the_desktop_filters() {
        let descriptor = |key: &str| DESCRIPTORS.iter().find(|d| d.key == key).unwrap();
        let covered = descriptor("pause_when_covered");
        assert_eq!(covered.scope, Scope::AppOnly);
        assert!(covered.android.is_none());
        assert!(descriptor("follow_engine_limit").android.is_none());
        assert_eq!(descriptor("music_enabled").scope, Scope::Everywhere);
        let music = descriptor("music_enabled");
        assert_ne!(music.android.unwrap().1, music.help);
        assert!(descriptor("music_ripples").android.is_some());
        for key in ["music_color_source", "calm_frame_rate"] {
            let d = descriptor(key);
            assert!(d.android.is_some_and(|(_, help)| help != d.help), "{key}");
        }
        assert_eq!(descriptor("calm_frame_rate").scope, Scope::AppOnly);
        assert_eq!(descriptor("music_color_source").scope, Scope::Everywhere);
        let power = descriptor("pause_on_battery");
        assert_eq!(power.scope, Scope::AppOnly);
        assert_ne!(power.android.unwrap().0, power.label);
        assert!(!Settings::default().pause_on_battery);
        for d in DESCRIPTORS.iter().filter(|d| d.android.is_some()) {
            if let Some((key, _)) = d.visible_if {
                assert!(descriptor(key).android.is_some());
            }
        }
    }

    #[test]
    fn defaults_round_trip_through_text() {
        let (read, problems) = Settings::from_text(&Settings::default().to_text());
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(read, Settings::default());
    }

    #[test]
    fn every_descriptor_matches_its_field_and_default() {
        let defaults = Settings::default();
        let mut keys = std::collections::HashSet::new();
        for d in DESCRIPTORS {
            assert!(keys.insert(d.key), "duplicate key {}", d.key);
            let value = defaults.get(d.key).expect("descriptor without a field");
            Settings::default().set(d.key, &value).expect("default is not accepted");
            if let Kind::Slider { default, min, max, step } = d.kind {
                assert!(min <= default && default <= max && step > 0.0, "{}", d.key);
            }
            if let Some((key, values)) = d.visible_if {
                for value in values.split('|') {
                    Settings::default().set(key, value).expect("visible_if names an impossible state");
                }
            }
        }
    }

    #[test]
    fn values_are_clamped_and_bad_input_is_rejected() {
        let mut s = Settings::default();
        s.set("wave_speed", "99").unwrap();
        assert_eq!(s.wave_speed, 5.0);
        assert_eq!(s.set("wave_speed", "NaN"), Err(SetError::InvalidValue));
        assert_eq!(s.set("month", "13"), Err(SetError::InvalidValue));
        assert_eq!(s.set("nope", "1"), Err(SetError::UnknownKey));
        assert_eq!(s.wave_speed, 5.0);
    }

    #[test]
    fn whatever_makes_things_faster_raises_the_pace() {
        let pace = |text: &str| Settings::from_text(text).0.pace();
        assert_eq!(pace(""), 1.0);
        for faster in
            ["wave_speed=2", "wave_height=2", "wave_scale=2", "sparkle_speed=3", "sparkle_spread=4", "sparkle_drift=-1"]
        {
            assert!(pace(faster) > 1.9, "{faster}");
        }
        // What nobody sees does not count.
        assert_eq!(pace("sparkle_spread=10\nsparkles_enabled=false"), 1.0);
        assert_eq!(pace("wave_speed=5\nwave_enabled=false"), 0.7);
    }

    #[test]
    fn the_frame_rate_has_no_limit_until_the_user_sets_one() {
        let mut s = Settings::default();
        assert_eq!(s.frame_rate_cap(), None);
        s.set("limit_frame_rate", "true").unwrap();
        s.set("frame_rate", "144").unwrap();
        assert_eq!(s.frame_rate_cap(), Some(144));
    }

    #[test]
    fn colours_accept_both_formats() {
        assert_eq!(Rgb::parse("#ff0080").unwrap().to_hex(), "#ff0080");
        assert_eq!(Rgb::parse("1 0 0.5"), Some(Rgb([1.0, 0.0, 0.5])));
        for bad in ["#ff00", "#ffggff", "1 0", "1 0 0 0", "", "#é0000"] {
            assert_eq!(Rgb::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_damaged_file_keeps_the_good_lines() {
        let (s, problems) = Settings::from_text("\u{feff}wave_speed = 2\nbogus\nwave_color = #102030\nunknown = 1\n");
        assert_eq!(s.wave_speed, 2.0);
        assert_eq!(s.wave_color.to_hex(), "#102030");
        assert_eq!(problems.len(), 2);
    }
}
