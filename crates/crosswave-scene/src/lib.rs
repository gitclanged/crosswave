//! Turns the asset pack and the settings into shaders, textures and a list of drawing passes per image.
//!
//! [`Scene`] is the whole animation. A front end creates the [`programs`](Scene::programs) and
//! [`textures`](Scene::textures), calls [`advance`](Scene::advance) with the time that has passed, and replays the
//! passes of [`frame`](Scene::frame).

#![forbid(unsafe_code)]

mod background;
mod births;
mod camera;
mod colors;
mod edges;
mod glow;
pub mod import;
mod music;
pub mod pass;
mod shader;
mod show;
mod textures;
pub mod timing;
mod twist;
pub mod views;

use std::fmt;
use std::sync::Arc;

use crosswave_assets::Assets;
use crosswave_core::clock::{LocalTime, look_at, smoothstep};
use crosswave_core::cloth::NODES;
use crosswave_core::cloth::{POINTS, STRANDS};
use crosswave_core::music::Levels;
use crosswave_core::params::{Dust, Library, Look, Mode};
use crosswave_core::settings::{MUSIC_MANUAL, Rgb, Settings};
use crosswave_core::sparkles::{self, Sparkles};
use crosswave_core::surface::{self, MESH};
use crosswave_core::trace::{self, Range};
use crosswave_core::wave::{Shape, Wave};
use crosswave_firmware::mnu;
use crosswave_rsx::CgProgram;

use background::{Fading, Moment};
use births::Bent;
use camera::{Framing, Placement};
use pass::{
    Blend, Draw, Format, Frame, Language, Output, Pass, Program, ProgramId, Size, Texture, TextureId, Upload, Vec4,
    Wrap,
};
use shader::{Linked, Part, link};
use show::{MOVES, Show, Swarm};
use twist::Twist;

/// The text of a file in `glue`, in the short form that the build script makes.
macro_rules! glue {
    ($name:literal) => {
        include_str!(concat!(env!("OUT_DIR"), "/", $name))
    };
}

/// The asset pack lacks something or holds something unexpected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Missing(String),
    Damaged(String),
    /// A shader uses something that the translator does not know.
    Shader(String, String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "the asset pack has no `{name}`"),
            Self::Damaged(name) => write!(f, "`{name}` in the asset pack is damaged"),
            Self::Shader(name, reason) => write!(f, "`{name}` cannot be translated: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

/// Seconds that the sparkles move on before the first image, so that the usual number is there.
const SPARKLE_WARM_UP: f32 = 6.0;
/// The most seconds between two images. More only pass after a stall.
const LONGEST: f32 = 1.0;
/// Seconds from the dark to the bright look when the console starts.
const RISING: f32 = 5.0;
/// The strongest pull of the drift setting, in the console's units of acceleration.
const DRIFT: f32 = 0.4;
/// Texels per sparkle and sparkles per row of the sparkle texture. The shader knows both numbers.
const DUST_TEXELS: usize = 3;
const DUST_PER_ROW: usize = 64;
/// Enough for the largest amount that the settings allow.
const DUST_ROWS: usize = 192;
/// Background and glow change so little that they are drawn again only after this many seconds: every second image at 60
/// per second, every seventh at 240. Compared with drawing them every time, no colour differs by more than 1/255.
const SLOW_PARTS: f32 = 0.026;
/// The same for the afterglow. Each time blurs it a little, so it should also look alike at every rate.
const SOFT_PARTS: f32 = 1.0 / 75.0;
/// Seconds after which nothing is left of an afterglow that got no new light.
const GONE: f32 = 20.0;

/// What one output shows.
#[derive(Clone, Copy)]
pub struct View<'a> {
    /// Chooses the set of [drawn](pass::Source::Drawn) textures, which the front end keeps for each output. Outputs of
    /// the same size with equal settings may share one.
    pub output: usize,
    pub width: u32,
    pub height: u32,
    /// The scene's settings, apart from those in [`PER_DISPLAY`](crosswave_core::settings::PER_DISPLAY).
    pub settings: &'a Settings,
}

impl View<'_> {
    /// Size of the picture before it is rotated.
    fn upright(&self) -> (u32, u32) {
        if self.settings.quarter_turns() % 2 == 1 { (self.height, self.width) } else { (self.width, self.height) }
    }

    /// As the wave fills more of a portrait screen, keep the short side's detail along the
    /// strands but spread the rows over the longer curves. Only the wave needs this budget.
    fn wave_height(&self) -> u32 {
        let (width, height) = self.upright();
        if width >= height || self.settings.tall_fill == 0.0 {
            return height;
        }
        // More of the ribbon enters the frame early in the zoom. Ease the row count toward
        // a square a little faster to cover that extra work, keeping full detail across it.
        let scale = self.settings.portrait_scale(width, height);
        let coverage = scale + 0.5 * self.settings.tall_fill * (1.0 - scale);
        (width as f32 / coverage).round() as u32
    }

    /// The size of a texture.
    pub fn size_of(&self, size: Size) -> (u32, u32) {
        let (width, height) = self.upright();
        match size {
            Size::Fixed(width, height) => (width, height),
            Size::Wave => {
                crosswave_core::desk::wave_size([width, self.wave_height()], self.settings.render_scale).into()
            }
            Size::Afterglow if !self.has_afterglow() => (1, 1),
            // Soft light needs no more, whatever the display has.
            Size::Afterglow if width < height => (540, 960),
            Size::Afterglow => (960, 540),
        }
    }

    /// The sizes that change with the output and its settings: of the wave and of its afterglow. The front end needs new
    /// drawn textures when they do. While the second one stays the same, the textures of that size have to keep their content.
    pub fn drawn_sizes(&self) -> [(u32, u32); 2] {
        [Size::Wave, Size::Afterglow].map(|size| self.size_of(size))
    }

    fn has_afterglow(&self) -> bool {
        let Settings { music_enabled, music_mode, music_afterglow, music_shimmer, wave_enabled, .. } = *self.settings;
        music_enabled && wave_enabled && (music_mode != MUSIC_MANUAL || music_afterglow > 0.0 || music_shimmer > 0.0)
    }
}

/// What the drawn textures of one output hold.
#[derive(Clone, Copy, Default)]
struct Drawn {
    sizes: [(u32, u32); 2],
    /// Seconds since background and glow were drawn.
    slow_parts: Option<f32>,
    /// Whether the wave has not moved since it was drawn.
    wave: bool,
    /// Which of its two textures holds the latest afterglow, and for how many seconds.
    afterglow: Option<(usize, f32)>,
    /// Whether the background is the one with the music's colours.
    fine: bool,
}

/// Indices into [`Scene::programs`].
#[derive(Clone)]
struct Programs {
    background: ProgramId,
    gradient: ProgramId,
    wave: ProgramId,
    glare: ProgramId,
    spread_x: ProgramId,
    spread_y: ProgramId,
    glow: ProgramId,
    picture: ProgramId,
    afterglow: ProgramId,
    picture_afterglow: ProgramId,
    sparkles: [ProgramId; 2],
    music: [MusicBackground; 2],
}

#[derive(Clone)]
struct MusicBackground {
    monthly: ProgramId,
    gradient: ProgramId,
    uniforms: usize,
}

/// Indices into [`Scene::textures`].
#[derive(Clone)]
struct Textures {
    /// January to December by day, then by night.
    months: TextureId,
    stripes: TextureId,
    fresnel: TextureId,
    encode: TextureId,
    iridescent: TextureId,
    net: TextureId,
    trace: TextureId,
    dust: TextureId,
    background: TextureId,
    /// The same with the colours of the music. Their edges would show the large pixels of the console's.
    fine_background: TextureId,
    wave: TextureId,
    glare: TextureId,
    spread_x: TextureId,
    spread_y: TextureId,
    glow: TextureId,
    afterglow: [TextureId; 2],
}

#[derive(Clone)]
pub struct Scene {
    library: Library,
    settings: Settings,
    playing: bool,
    /// The same with what the visualizer has chosen for itself.
    directed: Settings,
    linked: std::sync::Arc<[Linked]>,
    /// The same programs as in `linked`, as the front ends see them.
    list: Vec<Program>,
    programs: Programs,
    textures: Vec<Texture>,
    ids: Textures,
    edges: std::sync::Arc<edges::Edges>,
    now: LocalTime,
    look: Option<Look>,
    /// Elapsed seconds of the start-up, from the dark look to the bright one.
    intro: Option<f32>,
    sky: Fading,
    /// Degrees that the colour cycle has turned.
    turn: f32,
    wave: Wave,
    /// Drawing a past moment only needs its control net and clock, never another running cloth.
    recorded: Option<Box<(crosswave_core::wave::Net, f64)>>,
    music: Option<music::Music>,
    show: Show,
    colours: colors::Colours,
    listening: music::Listening,
    /// What the music did to the sparkles at the last two of their steps.
    swarm: [Swarm; 2],
    /// Height of the wave's middle on the screen, from -1 to 1.
    middle: f32,
    /// Shape of an output that shows this scene, upright. The wave has to fill it while it spins.
    aspect: f32,
    /// Whether nothing has been drawn since the last step.
    fresh: bool,
    sparkles: Arc<Sparkles>,
    /// More of them while music plays. They have a pool of their own, so that the console's return unchanged.
    sparks: Option<Arc<Sparkles>>,
    /// Sparkle steps that are due, as a fraction below 1 after each image.
    pending: f32,
    /// Amount and spread in the texture and the number they come to, unless the sparkles have moved since.
    dust: Option<([f32; 2], u32)>,
    /// Whether the texture holds the present wave.
    net: bool,
    /// Whether the texture holds the present form of the sound.
    trace: bool,
    outputs: Vec<Drawn>,
}

impl Scene {
    pub fn new(assets: &Assets, language: Language) -> Result<Self, Error> {
        let library = library(assets)?;
        let (linked, programs) = programs(assets, language)?;
        let (textures, ids) = textures(assets)?;
        let edges = edges::Edges::new(console(assets, BACKGROUND)?, &textures[..2 * textures::MONTHS]);
        let now = LocalTime::new(2000, 1, 1, 12.0);
        let day = *library.look(Mode::Day);
        Ok(Self {
            playing: false,
            library,
            settings: Settings::default(),
            directed: Settings::default(),
            list: linked.iter().map(|l| l.program.clone()).collect(),
            linked: linked.into(),
            programs,
            textures,
            ids,
            edges: edges.into(),
            now,
            look: None,
            intro: None,
            sky: Fading::default(),
            turn: 0.0,
            wave: Wave::new(&day.line, Shape { height: 1.0, thickness: 1.0 }),
            recorded: None,
            music: None,
            show: Show::default(),
            colours: colors::Colours::default(),
            swarm: [Swarm::REST; 2],
            listening: music::Listening::new(&Settings::default()),
            middle: 0.0,
            aspect: 16.0 / 9.0,
            fresh: true,
            sparkles: Arc::default(),
            sparks: None,
            pending: 0.0,
            dust: None,
            net: false,
            trace: false,
            outputs: Vec::new(),
        })
    }

    pub fn programs(&self) -> &[Program] {
        &self.list
    }

    pub fn textures(&self) -> &[Texture] {
        &self.textures
    }

    /// Gives back the memory of everything that a front end needs only once: the programs' source and the contents of
    /// the fixed textures.
    pub fn forget_sources(&mut self) {
        // No copy of the scene exists yet, so nothing else holds these.
        let linked = std::sync::Arc::get_mut(&mut self.linked).into_iter().flatten().map(|linked| &mut linked.program);
        for program in self.list.iter_mut().chain(linked) {
            (program.vertex, program.fragment) = Default::default();
        }
        for texture in &mut self.textures {
            if let pass::Source::Fixed(levels) = &mut texture.source {
                *levels = Vec::new();
            }
        }
    }

    /// How everything moves. With several outputs, these are the [settings that suit all of
    /// them](crosswave_core::displays::shared_motion). Also needed after the settings of a [`View`] have changed.
    pub fn set_settings(&mut self, settings: &Settings) {
        let mut settings = settings.clone();
        settings.adopt_preset();
        if settings.boot_intro && !self.settings.boot_intro {
            self.intro = Some(0.0);
            self.look = None;
            self.sky = Fading::default();
        }
        if !settings.music_may_color() {
            self.colours.reset();
        }
        if !settings.use_cover() {
            self.colours.cover = None;
        }
        if !settings.sparkles_enabled {
            // Without steps they would never burn down.
            self.sparks = None;
        }
        if !settings.music_enabled {
            self.end_show();
            if settings.sparkle_speed == 0.0 {
                // They only burn down while they move.
                self.sparks = None;
            }
        }
        let shape = Shape { height: settings.wave_height, thickness: settings.wave_thickness };
        self.directed.clone_from(&settings);
        self.settings = settings;
        self.wave.set_shape(&self.look().line, shape);
        let mut outputs = std::mem::take(&mut self.outputs);
        self.forget_textures();
        // The afterglow is the only thing that the next image cannot draw again.
        for output in &mut outputs {
            *output = Drawn { sizes: output.sizes, afterglow: output.afterglow, ..Drawn::default() };
        }
        self.outputs = outputs;
    }

    /// The wave and the sparkles are as if no music had ever played.
    fn end_show(&mut self) {
        self.music = None;
        self.show = Show::default();
        self.swarm = [Swarm::REST; 2];
    }

    /// The next image draws and uploads everything again. Needed after the front end has lost its textures.
    pub fn forget_textures(&mut self) {
        self.forget_uploads();
        self.outputs.clear();
    }

    /// The next image needs fresh data after drawing another moment into the same upload textures.
    pub fn forget_uploads(&mut self) {
        self.dust = None;
        self.net = false;
        self.trace = false;
    }

    /// Forgets all outputs except the first `count`.
    pub fn keep_outputs(&mut self, count: usize) {
        self.outputs.truncate(count);
    }

    /// Only a palette crosses from the front end. Silence holds the last colours through the settling time.
    pub fn set_cover(&mut self, palette: Option<crosswave_core::cover::Palette>) {
        if self.settings.use_cover() {
            let quiet = !self.colours.active() && !self.show.leaves_light(&self.directed);
            colors::Cover::change(&mut self.colours.cover, palette, quiet);
        }
    }

    /// Whether a player says that it is playing something. Then a silence belongs to the song, and its colours stay.
    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
    }

    /// Moves everything on by `seconds` of real time.
    pub fn advance(&mut self, seconds: f32, now: LocalTime) {
        let seconds = seconds.min(LONGEST);
        self.now = now;
        self.fresh = true;
        let [mut heard, mut near, mut colours] = [Levels::default(); 3];
        let mut says = 0.0;
        self.listening.advance(seconds, &self.directed);
        if let Some(music) = &mut self.music {
            music.advance(seconds);
            (heard, near, colours, says) = (music.heard(), music.near(), music.colours(), music.says());
            if Range::from_index(self.directed.music_wave_range) == Range::Bass {
                // Then a clap is no beat for what the wave does.
                let Levels { hit, beat, .. } = heard.heard(Range::Bass);
                heard = Levels { hit, beat, beat_high: 0.0, ..heard };
            }
        }
        let drop = self.show.advance(seconds, heard, near, says, &self.directed);
        if self.colours.cover.is_some() && (self.playing || heard.level > 0.05 || !self.colours.active()) {
            colors::Cover::advance(&mut self.colours.cover, seconds);
        }
        if self.settings.music_may_color() {
            let (tension, playing) = (self.show.tension(), self.playing);
            let heard = colors::Heard { part: colours, whole: heard, drop, tension, playing };
            self.colours.advance(seconds, &heard, &self.directed);
        }
        let first = self.look.is_none();
        self.advance_look(seconds);
        let cycle = self.settings.hue_cycle;
        self.turn = if cycle > 0.0 { (self.turn + seconds * cycle) % 360.0 } else { 0.0 };
        self.net = false;
        self.trace = false;
        for output in &mut self.outputs {
            output.wave = false;
            output.slow_parts = output.slow_parts.map(|age| age + seconds);
            output.afterglow =
                output.afterglow.map(|(texture, age)| (texture, age + seconds)).filter(|(_, age)| *age < GONE);
        }
        if first {
            for _ in 0..(SPARKLE_WARM_UP * sparkles::STEP_RATE) as u32 {
                self.wave.advance(&self.look().line, 1.0 / sparkles::STEP_RATE);
                self.step_sparkles();
            }
        }
        let swarm = self.show.swarm(&self.directed);
        self.pending += seconds * sparkles::STEP_RATE * self.settings.sparkle_speed * swarm.speed;
        let steps = self.pending as u32;
        self.pending -= steps as f32;
        // Sparkles start where the wave moves, so each of their steps needs the wave of that moment.
        let slices = steps.max(1);
        for _ in 0..slices {
            self.wave.advance(&self.look().line, seconds * self.settings.wave_speed / slices as f32);
            if steps > 0 {
                self.step_sparkles();
            }
        }
        if steps > 0 {
            self.swarm = [self.swarm[1], swarm];
        } else if self.settings.sparkle_speed == 0.0 {
            // Sparkles that stand still have no steps, but they still follow the music.
            if self.swarm != [swarm; 2] {
                (self.swarm, self.dust) = ([swarm; 2], None);
            }
            if self.sparks.is_some() && self.show.is_over() {
                (self.sparks, self.dust) = (None, None);
            }
        }
    }

    fn step_sparkles(&mut self) {
        if !self.settings.sparkles_enabled {
            return;
        }
        let look = self.look();
        let world = camera::world(&look.line);
        let net = self.wave.net().map(|p| {
            let [x, y, z, _] = camera::transform(&world, p);
            [x, y, z]
        });
        let amount = self.settings.sparkle_count.max(1.0);
        // The console's wave never stops. When the user stops it, the sparkles should not disappear.
        let always = self.settings.wave_speed == 0.0;
        let dust = Dust { gravity: look.dust.gravity + DRIFT * self.settings.sparkle_drift, ..look.dust };
        let mut music = self.music.take();
        let births = music.as_mut().map_or(0, |music| music.births());
        // Only the birthplace turns with the cloth. Once airborne a sparkle keeps its own course.
        let bent =
            Bent::new(&net, music.as_ref(), &self.show, &self.directed, (self.middle, self.aspect), self.twist());
        let surface = |column: usize, row: usize| surface::vertex(&net, column, row);
        let place = |bounces: bool| {
            let bent = bent.as_ref();
            move |column: usize, row: usize| bent.map(|bent| bent.place(column, row, bounces))
        };
        Arc::make_mut(&mut self.sparkles).step(&dust, amount, always, camera::VIEW, &surface, &place(true));
        self.step_sparks(births, &dust, &net, music.as_ref(), &place(false));
        self.music = music;
        self.dust = None;
    }

    /// The sparkles that music throws off the crests of the sound.
    fn step_sparks(
        &mut self,
        births: usize,
        dust: &Dust,
        net: &[[f32; 3]; NODES],
        music: Option<&music::Music>,
        shown: &impl Fn(usize, usize) -> Option<[f32; 3]>,
    ) {
        if births > 0 {
            self.sparks.get_or_insert_default();
        }
        let Some(sparks) = &mut self.sparks else { return };
        // Short-lived and quick, so that the eye connects them with the beat.
        let dust = Dust {
            aging_speed: 3.5 * dust.aging_speed,
            emit_vel_mul: 1.2 * dust.emit_vel_mul,
            friction: 2.0 * dust.friction,
            ..*dust
        };
        let open = self.show.open();
        let screen = camera::view_projection();
        let (width, height) = (screen[0][0], screen[1][1]);
        let middle = [0.0, self.middle];
        let spun = camera::spun(self.show.angle(), width.recip() * height).around(middle, middle);
        let flipped = self.show.flipped();
        let crest = |column: usize, row: usize| {
            let [x, y, z] = surface::vertex(net, column, row);
            let Some(music) = music else { return ([x, y, z], 0.0) };
            let clip = camera::transform(&screen, [x, y, z]);
            let depth = row as f32 / (surface::MESH - 1) as f32;
            let [across, up] = [clip[0] / clip[3], clip[1] / clip[3]];
            let lift = music.lift_at(0.5 + 0.5 * across, depth, open);
            let mut place = [across, up + lift];
            if flipped > 0.5 {
                place = [-place[0], 2.0 * self.middle - place[1]];
            }
            let [right, top] = spun.place(place);
            ([x + (right - across) * clip[3] / width, y + (top - up) * clip[3] / height, z], lift)
        };
        Arc::make_mut(sparks).throw(&dust, births, camera::VIEW, &crest, shown);
        if sparks.is_empty() {
            self.sparks = None;
        }
    }

    fn look(&self) -> Look {
        self.look.unwrap_or(*self.library.look(Mode::Day))
    }

    /// What decides how the sky looks at this time, if the settings leave that to the clock and the calendar.
    fn moment(&self, now: &LocalTime) -> Moment {
        let season = self.settings.fixed_month().map_or_else(|| background::season(now), |month| month as f32 - 1.0);
        Moment { hour: self.settings.fixed_hour().unwrap_or(now.hour), season }
    }

    /// The colours at the top and the bottom of a calm picture at this time, without what the wave, its glow and the music add.
    /// The front end does not have to read anything back. The colours of a month take a fraction of a millisecond.
    pub fn background_colours(&self, now: LocalTime) -> [Rgb; 2] {
        self.background_colours_for(now, (16, 9))
    }

    /// The same colors for a particular upright display, taking its crop into account.
    pub fn background_colours_for(&self, now: LocalTime, size: (u32, u32)) -> [Rgb; 2] {
        let settings = &Settings { hue_shift: self.settings.hue_shift + self.turn, ..self.settings.clone() };
        let moment = self.moment(&now);
        if settings.custom_colors() {
            return background::own_colors(settings, [(moment, 1.0)].into_iter()).map(|color| {
                let [r, g, b, _] = background::adjust(settings, color);
                Rgb([r, g, b])
            });
        }
        let crop = Framing::new(settings, size, 1.0).amount;
        self.edges.colours(settings, &look_at(&self.library, moment.hour), moment, crop)
    }

    fn advance_look(&mut self, seconds: f32) {
        let present = self.look();
        let mut started = false;
        if self.look.is_some()
            && let Some(elapsed) = &mut self.intro
        {
            *elapsed += seconds;
            if *elapsed > RISING {
                self.intro = None;
                started = true;
            }
        }
        // The console shows its start-up at ten in the morning.
        let clock = self.moment(&self.now);
        let hour = if self.intro.is_some() { 10.0 } else { clock.hour };
        self.sky.advance(seconds, Moment { hour, ..clock }, &present, started);
        self.look = Some(match (self.intro, self.look) {
            (Some(_), None) => *self.library.look(Mode::ColdBoot1),
            // The console removes one percent of the distance per image.
            (Some(_), Some(look)) => {
                Look::mix(&look, self.library.look(Mode::ColdBoot2), 1.0 - 0.99_f32.powf(60.0 * seconds))
            }
            (None, _) => self.sky.look(&look_at(&self.library, hour)),
        });
    }

    /// Describes one image.
    pub fn frame(&mut self, view: &View<'_>) -> Frame {
        self.region(view, [0., 0., 1., 1.])
    }

    /// Crop the finished picture, including the sparkles. The wave, all its light and the camera still see the
    /// entire desk. Fractions are measured from the top left of the rotated picture.
    pub fn region(&mut self, view: &View<'_>, [x, y, w, h]: Vec4) -> Frame {
        let look = self.look();
        let mut frame = Frame::default();
        let settings = view.settings;
        let sizes = view.drawn_sizes();
        if self.outputs.len() <= view.output {
            self.outputs.resize(view.output + 1, Drawn::default());
        }
        let Drawn { slow_parts, wave, afterglow, fine, .. } = match self.outputs[view.output] {
            drawn if drawn.sizes == sizes => drawn,
            // The next image cannot draw the light again, and its textures stay when only the wave gets finer or coarser.
            drawn => Drawn { afterglow: drawn.afterglow.filter(|_| drawn.sizes[1] == sizes[1]), ..Drawn::default() },
        };
        let reuse = slow_parts.is_some_and(|age| age < SLOW_PARTS);
        if std::mem::take(&mut self.fresh) {
            // Displays that share a show also share the sparkles, so the first one decides.
            let (width, height) = view.upright();
            self.aspect = width as f32 / height.max(1) as f32;
        }
        let slow_parts = slow_parts.filter(|_| reuse).or(Some(0.0));
        // Until the background is drawn again, show the one that has been drawn.
        let fine = if reuse { fine } else { self.colours.active() };
        let background = if fine { self.ids.fine_background } else { self.ids.background };
        let framing = self.framing(view, &look);
        self.outputs[view.output] = Drawn { sizes, slow_parts, wave: true, afterglow, fine };
        if !reuse {
            self.background(view, &look, background, framing, &mut frame);
        }
        if !self.trace
            && let Some(data) = self.music.as_ref().and_then(|music| music.sheet())
        {
            self.trace = true;
            frame.uploads.push(Upload { texture: self.ids.trace, data });
        }
        if settings.wave_enabled && !wave {
            self.wave(view, &look, framing, &mut frame);
        }
        let afterglow = (view.has_afterglow() && self.show.leaves_light(&self.directed))
            .then(|| self.afterglow(view, framing, &mut frame));
        let mut light = self.light(settings, &look);
        if settings.glare > 0.0 && !reuse {
            self.glow(settings, &look, light, background, &mut frame);
        }
        // Half a texel of the wave, but never less than a quarter of a pixel, so that the reads cover the whole pixel.
        let apart = 0.5 / settings.render_scale.min(2.0);
        let (width, _) = view.upright();
        let height = view.wave_height();
        // The console adds its glow upside down. Nobody can see that with its dark pictures. Brighter ones would get a
        // ghost of the wave, so whatever the user adds to the original glows in the right place.
        let Settings { glare, brightness, .. } = *settings;
        let plain = self.music.as_ref().map_or(1.0, |music| music.plain());
        let original = if settings.custom_colors() || brightness > 1.0 {
            0.0
        } else {
            glare.min(1.0) * plain * (1. - settings.wave_twist.min(1.))
        };
        let mut effects = [glare - original, apart / width.max(1) as f32, apart / height.max(1) as f32, original];
        if let Some(music) = &self.music {
            music.light(&mut light, &mut effects, glare);
        }
        let mut program = self.programs.picture;
        let mut own = [light[0], light[1], light[2], effects, [0.0; 4], [0.0; 4], [0.0; 4]];
        let mut textures = vec![background, self.ids.wave, self.ids.glow];
        if let Some(texture) = afterglow {
            program = self.programs.picture_afterglow;
            own[4..].copy_from_slice(&self.show.colours(&light[1..], &self.directed, self.colours.cover.as_deref()));
            textures.push(texture);
        }
        let own = &own[..if afterglow.is_some() { own.len() } else { 4 }];
        let crop = [w, h, 2. * x + w - 1., 1. - 2. * y - h];
        let uniforms = self.linked[program].uniforms(|_| None, &[camera::rotation(settings), crop], own);
        frame.passes.push(Pass {
            program,
            output: Output::Screen,
            clear: None,
            blend: Blend::Replace,
            draw: Draw::FullScreen,
            uniforms,
            textures,
        });
        if settings.sparkles_enabled && settings.sparkle_brightness > 0.0 {
            self.draw_sparkles(view, &look.dust, crop, framing, &mut frame);
        }
        frame
    }

    /// A pass that covers its output and only has uniforms of our own.
    fn pass(&self, program: ProgramId, output: Output, uniforms: &[Vec4], textures: &[TextureId]) -> Pass {
        Pass {
            program,
            output,
            clear: None,
            blend: Blend::Replace,
            draw: Draw::FullScreen,
            uniforms: self.linked[program].uniforms(|_| None, &[], uniforms),
            textures: textures.to_vec(),
        }
    }

    fn framing(&self, view: &View<'_>, look: &Look) -> Framing {
        let plain = self.music.as_ref().map_or(1.0, |music| music.plain());
        let mut framing = Framing::new(view.settings, view.upright(), plain);
        let swing = 1. - twist::blend(view.settings.wave_twist);
        if framing.amount > 0.0 && plain > 0.0 && swing > 0. {
            // Leave room for the sound and for a wave standing on end. A half turn reverses
            // a bow but preserves a slope, including when the cloth turns itself right side up.
            let strength = 1.65 * framing.amount * plain * self.show.level() * swing;
            let [slope, bow] = camera::swing(&self.picture_net(), &look.line);
            let side = self.show.angle().cos() * (1.0 - 2.0 * self.show.flipped());
            framing.swing = [strength * slope, strength * bow * side];
        }
        framing
    }

    /// Where a part of the wave is on the screen, from 0 to 1 to the right and up. `along` runs from its start to its end. The
    /// form of the sound does not count, because it jumps too quickly for the background.
    fn part_of_wave(&self, view: &View<'_>, look: &Look, along: f32, framing: Framing) -> [f32; 2] {
        let world = camera::world(&look.line);
        let net = self.picture_net().map(|point| {
            let [x, y, z, _] = camera::transform(&world, point);
            [x, y, z]
        });
        let column = (along * (MESH - 1) as f32) as usize;
        let [x, y, _, w] = camera::transform(&camera::view_projection(), surface::vertex(&net, column, MESH / 2));
        let [x, y, w] = self.twist().place([x, y, w], column, MESH / 2);
        let [mut across, mut up] = [x / w, y / w];
        // While the wave turns over, its parts pass through the middle.
        let side = 1.0 - 2.0 * self.show.flipped();
        (across, up) = (side * across, self.middle + side * (up - self.middle));
        // Even if the user has moved the wave off the screen, its colours come from somewhere near.
        framing.bend(self.placement(view, framing).place([across, up])).map(|v| (0.5 + 0.5 * v).clamp(0.0, 1.0))
    }

    fn background(&self, view: &View<'_>, look: &Look, texture: TextureId, framing: Framing, frame: &mut Frame) {
        let settings = view.settings;
        let output = Output::Texture(texture);
        // With music colours off, keep Auto's original small shifts. Its own fade may outlast the settling time.
        let directed = if self.settings.music_may_color() || self.settings.keeps_colors() {
            self.settings.hue_shift
        } else if let Some(cover) = &self.colours.cover {
            self.directed.hue_shift + cover.amount() * (self.settings.hue_shift - self.directed.hue_shift)
        } else {
            self.directed.hue_shift
        };
        let hue_shift = settings.hue_shift + self.turn + directed - self.settings.hue_shift;
        let settings = &Settings { hue_shift, ..settings.clone() };
        let sky = &look.sky;
        let tone = [look.hdr.exposure, 1.0 / look.hdr.white_level.powi(2), 0.0, 0.0];
        let music = self.colours.active();
        let mut place = [[0.5; 4]; 2];
        if music {
            let [[a, b], [c, d]] = self.colours.parts().map(|part| self.part_of_wave(view, look, part, framing));
            let (width, height) = view.upright();
            let aspect = width.max(1) as f32 / height.max(1) as f32;
            place = [[a, b, c, d], [aspect.max(1.0), aspect.recip().max(1.0), 0.0, 0.0]];
        }
        let variant = &self.programs.music[usize::from(self.colours.cover.is_some())];
        if settings.custom_colors() {
            let light = self.intro.map_or(1.0, |elapsed| smoothstep(elapsed / RISING));
            let [top, bottom] = background::own_colors(settings, self.sky.parts())
                .map(|color| background::adjust(settings, color).map(|channel| channel * light));
            if music {
                let mut own = [[0.0; 4]; 2 + colors::WITH_COVER];
                let own = &mut own[..2 + variant.uniforms];
                own[..2].copy_from_slice(&[top, bottom]);
                self.colours.write(&mut own[2..], tone, 1.0, &place);
                frame.passes.push(self.pass(variant.gradient, output, own, &[]));
            } else {
                frame.passes.push(self.pass(self.programs.gradient, output, &[top, bottom, tone], &[]));
            }
            return;
        }
        let tints = [[sky.r1, sky.g1, sky.b1, 1.0], [sky.r2, sky.g2, sky.b2, 1.0]];
        let program = if music { variant.monthly } else { self.programs.background };
        for (moment, weight) in self.sky.parts() {
            let values = background::uniforms(sky, moment);
            // With music, blend the two skies after matching their lightness.
            let mut own = [[0.0; 4]; 5 + colors::WITH_COVER];
            own[..3].copy_from_slice(&background::color_matrix(settings));
            own[3..5].copy_from_slice(&tints);
            let own = if music {
                own[3][3] = weight;
                self.colours.write(&mut own[5..5 + variant.uniforms], tone, look.hdr.glare_threshold, &place);
                &own[..5 + variant.uniforms]
            } else {
                own[..3].as_flattened_mut().iter_mut().for_each(|factor| *factor *= weight);
                &own[..5]
            };
            let month = moment.season as usize;
            let (this, next) = (month % textures::MONTHS, (month + 1) % textures::MONTHS);
            let picture = |month: usize, night: usize| self.ids.months + night * textures::MONTHS + month;
            frame.passes.push(Pass {
                program,
                output,
                clear: None,
                blend: if frame.passes.is_empty() { Blend::Replace } else { Blend::Add },
                draw: Draw::FullScreen,
                uniforms: self.linked[program].uniforms(
                    |name| values.iter().find(|(known, _)| *known == name).map(|(_, v)| [*v, 0.0, 0.0, 0.0]),
                    &[[1.0 - framing.amount, 0.0, 0.0, 0.0]],
                    own,
                ),
                textures: vec![picture(this, 0), picture(next, 0), picture(this, 1), picture(next, 1)],
            });
        }
    }

    fn picture_net(&self) -> crosswave_core::wave::Net {
        self.recorded.as_deref().map_or_else(|| self.wave.net(), |(net, _)| *net)
    }

    fn twist(&self) -> Twist {
        let time = self.recorded.as_deref().map_or_else(|| self.wave.elapsed(), |(_, time)| *time);
        Twist::new(self.settings.wave_twist, time)
    }

    fn projected(&mut self, line: &crosswave_core::params::Line) -> Vec<Vec4> {
        let matrix = camera::multiply(&camera::view_projection(), &camera::world(line));
        let mut data: Vec<_> = self.picture_net().iter().map(|point| camera::transform(&matrix, *point)).collect();
        if let Some(music) = &self.music {
            music.bend(&mut data);
            self.middle = data.iter().map(|[_, y, _, w]| y / w).sum::<f32>() / data.len() as f32;
        }
        data
    }

    fn wave(&mut self, view: &View<'_>, look: &Look, framing: Framing, frame: &mut Frame) {
        let line = &look.line;
        if !self.net {
            self.net = true;
            let data = self.projected(line);
            frame.uploads.push(Upload { texture: self.ids.net, data });
        }
        // Sound has smaller folds than the console's mesh can show.
        let lift = self.music.as_ref().map_or(0.0, |music| music.lift());
        let parts = if lift != 0.0 { 3.0 } else { 1.0 };
        let threads = self.music.as_ref().map_or(0.0, |music| music.threads());
        // Many folds on top of each other would only be white.
        let folded = self.music.as_ref().map_or(1.0, |music| 0.7 + 0.3 * music.plain());
        // Opening the strands spreads their light over a larger area.
        let brightness = line.brightness * folded * (1. + 0.35 * view.settings.wave_twist.min(1.));
        let value = |name: &str, light: f32| {
            let value = match name {
                "_Fresnel" => line.fresnel * view.settings.wave_edge_glow,
                "_Brightness" => brightness * light,
                "_MipmapBias" => line.mipmap_bias,
                "_Spacing" => line.spacing,
                "_Thinness" => line.thinness,
                _ => return None,
            };
            Some([value, 0.0, 0.0, 0.0])
        };
        let (width, height) = view.upright();
        let usual = framing.base;
        let curve = usual.swing(framing.swing);
        let twist = self.twist();
        let pass =
            |placement: Placement, form: Vec4, moves: &[Vec4; MOVES], own: [Vec4; 4], [light, shows]: [f32; 2]| Pass {
                program: self.programs.wave,
                output: Output::Texture(self.ids.wave),
                clear: None,
                blend: Blend::Add,
                // The shader finds its place in the mesh by the same number.
                draw: Draw::Grid { columns: (MESH as u32 - 1) * form[1] as u32 + 1, rows: MESH as u32 },
                uniforms: self.linked[self.programs.wave].uniforms(
                    |name| value(name, light),
                    &[
                        &[placement.turn, placement.shift, form, [1.0, 0.0, 0.0, 0.0]],
                        &moves[..],
                        &own,
                        &curve,
                        &[twist.shape, twist.phase],
                    ]
                    .concat(),
                    &[[shows, 0.0, 0.0, 0.0]],
                ),
                textures: vec![self.ids.net, self.ids.trace, self.ids.stripes, self.ids.fresnel, self.ids.encode],
            };
        // Ripples that are under way come to their end, even without music.
        let plain = self.music.as_ref().map_or(1.0, |music| music.plain());
        let mut moves = self.show.moves(plain, &self.directed);
        moves[4][1..3].copy_from_slice(&self.show.flips(self.middle));
        let place = self.placement(view, framing);
        let open = self.show.open();
        let whole = pass(place, [lift, parts, threads, open], &moves, [[0.0; 4]; 4], [1.0; 2]);
        frame.passes.push(Pass { clear: Some([0.0; 4]), ..whole });
        // They may still be fading when the sound has gone.
        let extra_lift = self.music.as_ref().map_or(0.0, |music| music.extra_lift());
        for extra in self.show.ribbons(width as f32 / height.max(1) as f32, self.middle) {
            let form = [lift, 2.0, threads, open];
            let own = extra.own(extra_lift, place);
            frame.passes.push(pass(usual.after(extra.placement), form, &moves, own, extra.light));
        }
    }

    /// Where the wave is on an output. It may be spinning.
    fn placement(&self, view: &View<'_>, framing: Framing) -> Placement {
        let (width, height) = view.upright();
        let usual = framing.base;
        match self.show.angle() {
            0.0 => usual,
            angle => {
                let middle = [0.0, self.middle];
                usual.after(camera::spun(angle, width as f32 / height.max(1) as f32).around(middle, middle))
            }
        }
    }

    /// Moves the afterglow on. Returns the texture that holds it.
    fn afterglow(&mut self, view: &View<'_>, framing: Framing, frame: &mut Frame) -> TextureId {
        let held = self.outputs[view.output].afterglow;
        let (last, _) = held.unwrap_or((1, 0.0));
        if held.is_some_and(|(_, age)| age < SOFT_PARTS) {
            return self.ids.afterglow[last];
        }
        let next = 1 - last;
        let (width, height) = view.upright();
        let aspect = width as f32 / height.max(1) as f32;
        let placement = self.placement(view, framing);
        let middle = if view.settings.wave_twist > 0. {
            self.part_of_wave(view, &self.look(), 0.5, framing)
        } else {
            framing.bend(placement.place([0.0, self.middle])).map(|v| 0.5 + 0.5 * v)
        };
        let (x, y) = (placement.turn[1] * aspect, placement.turn[3]);
        let length = x.hypot(y).max(1e-6);
        let up = 1.0 - 2.0 * self.show.flipped();
        frame.passes.push(self.pass(
            self.programs.afterglow,
            Output::Texture(self.ids.afterglow[next]),
            &self.show.light(held.map(|(_, age)| age), aspect, middle, [x / length * up, y / length * up]),
            &[self.ids.afterglow[last], self.ids.wave],
        ));
        self.outputs[view.output].afterglow = Some((next, 0.0));
        self.ids.afterglow[next]
    }

    /// The uniforms that `glue/tone.glsl` needs.
    fn light(&self, settings: &Settings, look: &Look) -> [Vec4; 3] {
        let (sky, hdr) = (&look.sky, &look.hdr);
        let strength = if settings.wave_enabled { settings.wave_brightness } else { 0.0 };
        let [r, g, b] = settings.wave_color.0.map(|v| v * strength);
        [
            [hdr.exposure, 1.0 / hdr.white_level.powi(2), 1.0, hdr.glare_threshold],
            self.colours.accent([sky.r3 * r, sky.g3 * g, sky.b3 * b, 0.0], 0.0, 1.0),
            self.colours.accent([sky.r4 * r, sky.g4 * g, sky.b4 * b, 0.0], 1.0, 1.0),
        ]
    }

    fn glow(&self, settings: &Settings, look: &Look, light: [Vec4; 3], background: TextureId, frame: &mut Frame) {
        let ids = &self.ids;
        // The user's own colours should appear as chosen, so only the wave makes them glow.
        let removed = f32::from(u8::from(settings.custom_colors()));
        let samples = [glow::SAMPLES.0 as f32, glow::SAMPLES.1 as f32, removed, 0.0];
        let blur = glow::blur(&look.hdr);
        frame.passes.extend([
            self.pass(
                self.programs.glare,
                Output::Texture(ids.glare),
                &[light[0], light[1], light[2], samples],
                &[background, ids.wave],
            ),
            self.pass(self.programs.spread_x, Output::Texture(ids.spread_x), &blur, &[ids.glare]),
            self.pass(self.programs.spread_y, Output::Texture(ids.spread_y), &blur, &[ids.spread_x]),
            self.pass(self.programs.glow, Output::Texture(ids.glow), &glow::levels(&look.hdr), &[ids.spread_y]),
        ]);
    }

    /// Puts the sparkles into their texture. Returns their number.
    fn upload_sparkles(&self, settings: &Settings, dust: &Dust, sparkle_spread: f32, frame: &mut Frame) -> u32 {
        let Settings { sparkle_count, sparkle_variety, .. } = *settings;
        let [before, swarm] = self.swarm;
        // From the spread of the step before last to that of the last one, and there just before the next one.
        let spread = sparkle_spread * before.spread;
        let growth = sparkle_spread * (swarm.spread - before.spread) / dust.delta_time;
        let variety = (sparkle_variety + swarm.variety).min(1.0);
        // Another output may need more of them.
        let share = sparkle_count / self.settings.sparkle_count.max(1.0);
        let shown = self.sparkles.shown(share).map(|(slot, sparkle)| (slot, sparkle, 1.0));
        // Sparks start large and burn down.
        // The crests have lifted these already. A negative size keeps the shader from doing it again.
        let sparks = self
            .sparks
            .iter()
            .flat_map(|sparks| sparks.shown(1.0))
            .map(|(slot, spark)| (slot, spark, -(0.6 + 1.9 * (1.0 - spark.age).powi(2))));
        let most = self.sparkles.capacity() + self.sparks.as_ref().map_or(0, |sparks| sparks.capacity());
        let most = most.next_multiple_of(DUST_PER_ROW).min(DUST_PER_ROW * DUST_ROWS);
        let mut data: Vec<Vec4> = Vec::with_capacity(DUST_TEXELS * most);
        for (slot, sparkle, sign) in shown.chain(sparks).take(most) {
            let ([x, y, z], [vx, vy, vz]) = sparkle.scattered(spread, growth);
            let size = sign * Sparkles::size(slot, variety);
            data.extend([[x, y, z, sparkle.fade()], sparkle.rotation, [vx, vy, vz, size]]);
        }
        let count = (data.len() / DUST_TEXELS) as u32;
        if count > 0 {
            data.resize(data.len().next_multiple_of(DUST_TEXELS * DUST_PER_ROW), [0.0; 4]);
            frame.uploads.push(Upload { texture: self.ids.dust, data });
        }
        count
    }

    fn draw_sparkles(&mut self, view: &View<'_>, dust: &Dust, crop: Vec4, framing: Framing, frame: &mut Frame) {
        // Spread measures the way since birth, so even the farthest travellers still start on the cloth.
        let scatter = 1.0 + 1.4 * framing.amount;
        let spread = view.settings.sparkle_spread * scatter;
        let amount = [view.settings.sparkle_count, spread];
        let held = self.dust.filter(|(held, _)| *held == amount);
        let count = held.map_or_else(|| self.upload_sparkles(view.settings, dust, spread, frame), |(_, count)| count);
        self.dust = Some((amount, count));
        if count == 0 {
            return;
        }
        // Images between two steps show the sparkles on their way.
        let mut place = camera::placement_rotated(view.settings, framing.base);
        if crop != [1., 1., 0., 0.] {
            let [w, h, x, y] = crop;
            let local = Placement { turn: [1. / w, 0., 0., 1. / h], shift: [-x / w, -y / h, 0., 0.] };
            place = local.after(place);
        }
        let Placement { turn, mut shift } = place;
        shift[2..].copy_from_slice(&framing.swing);
        let (size, bright) = self.music.as_ref().map_or((1.0, 1.0), |music| music.burst());
        let [before, swarm] = self.swarm;
        let size = size * self.show.swarm(&self.directed).size * (1.0 + 0.2 * framing.amount);
        let swarm = Swarm { size, spread: swarm.spread.max(before.spread) * scatter, ..swarm };
        let matrices = [camera::view(), camera::view_projection()];
        let dance = self.music.as_ref().map_or(0.0, |music| music.dance()) * self.show.level();
        // Move each center with the wave but give its quad the same physical scale on both axes.
        let round = framing.round;
        let own = [turn, shift, [self.pending * dust.delta_time, dance, round, round.recip()]];
        let [r, g, b] = view.settings.sparkle_color.0.map(|v| v * view.settings.sparkle_brightness * bright);
        let colour = self.colours.accent([r, g, b, 1.0], 0.5, 0.6);
        let value = |name: &str| sparkle_uniform(view.settings, dust, name, &matrices, &swarm, colour);
        for program in self.programs.sparkles {
            frame.passes.push(Pass {
                program,
                output: Output::Screen,
                clear: None,
                blend: Blend::Add,
                draw: Draw::Quads { count },
                uniforms: self.linked[program].uniforms(value, &own, &[]),
                textures: vec![self.ids.dust, self.ids.trace, self.ids.iridescent],
            });
        }
    }
}

/// The row that a uniform such as `_Modelview[2]` asks for, from what follows its bracket. The names come from the update
/// file, so this may be anything.
fn row(matrix: &camera::Matrix, number: &str) -> Option<Vec4> {
    matrix.get(number.strip_suffix(']')?.parse::<usize>().ok()?).copied()
}

/// The value of one of the console's own uniforms for the sparkles.
fn sparkle_uniform(
    settings: &Settings,
    dust: &Dust,
    name: &str,
    [view, view_projection]: &[camera::Matrix; 2],
    swarm: &Swarm,
    colour: Vec4,
) -> Option<Vec4> {
    let [x, y, z] = camera::EYE;
    // The console describes the light in columns, and its programs take rows.
    let light = [
        [x, y, z, 1.0],
        [dust.spot_x, dust.spot_y, dust.spot_z, dust.specular_power],
        [dust.attn_x, dust.attn_y, dust.attn_z, 0.0],
        [dust.lambert_coeff, dust.specular_coeff, dust.exposure, dust.color_control],
    ];
    let light = std::array::from_fn(|row| light.map(|column| column[row]));
    let (near, far) = (dust.near_focus, dust.far_focus);
    let size = settings.sparkle_size * swarm.size;
    // The console's program hides sparkles outside this box.
    let [low, high] =
        sparkles::BOUNDS.map(|corner| corner.map(|v| v * (settings.sparkle_spread * swarm.spread).max(1.0)));
    if let Some((matrix, number)) = name.split_once('[') {
        return match matrix {
            "_ModelviewProjection" => row(view_projection, number),
            "_Modelview" => row(view, number),
            "_LightPack" => row(&light, number),
            _ => None,
        };
    }
    Some(match name {
        "_ParticleSize" => [dust.size_middle * size, dust.size_near * size, dust.size_far * size, 0.0],
        "_Darkness" => [dust.near_darkness, dust.far_darkness, 0.0, 0.0],
        "_Transparency" => [dust.fresnel, dust.global_alpha, 0.0, 0.0],
        "_Focus" => [near, near + dust.near_focus_dist, far, far + dust.far_focus_dist],
        "_FocusCurves" => [dust.near_focus_pow, dust.far_focus_pow, camera::FIELD_OF_VIEW, 0.0],
        "_NearControl" => [dust.size_align, dust.near_fuzziness, dust.near_align, 0.0],
        "_LifeBoundsMin" => [low[0], low[1], low[2], 0.0],
        "_LifeBoundsMax" => [high[0], high[1], high[2], 0.0],
        "_Glare" => [dust.glare, dust.glare_scale, dust.glare_p1, dust.glare_p2],
        "_FrontFacingQuaternion" => [0.0, 0.0, 0.0, 1.0],
        "_Color" => colour,
        "_Gamma" => [1.0, 0.0, 0.0, 0.0],
        "_IridescentExp" => [dust.iridescent_exp, 0.0, 0.0, 0.0],
        _ => return None,
    })
}

fn library(assets: &Assets) -> Result<Library, Error> {
    let mut files = Vec::new();
    for (name, data) in assets.iter().filter(|(name, _)| name.ends_with(".mnu")) {
        files.push((name, mnu::Settings::parse(data).map_err(|_| Error::Damaged(name.to_owned()))?));
    }
    let lookup = |file: &str, key: &str| files.iter().find(|(name, _)| *name == file)?.1.float(key);
    Library::load(&lookup).map_err(|e| Error::Missing(e.to_string()))
}

/// The console's program for the background.
const BACKGROUND: &str = "lib/moyou/back_colours0.fpo";

fn console(assets: &Assets, name: &str) -> Result<CgProgram, Error> {
    let data = assets.get(name).ok_or_else(|| Error::Missing(name.to_owned()))?;
    CgProgram::parse(data).map_err(|e| Error::Shader(name.to_owned(), e.to_string()))
}

fn programs(assets: &Assets, language: Language) -> Result<(Vec<Linked>, Programs), Error> {
    let console = |name: &str| console(assets, name);
    let background = console(BACKGROUND)?;
    let wave = [console("lib/moyou/lines1.vpo")?, console("lib/moyou/lines1.fpo")?];
    let quads = [console("lib/particles/particles_quads.vpo")?, console("lib/particles/particles_quads.fpo")?];
    let second = [console("lib/particles/particles_second.vpo")?, console("lib/particles/particles_second.fpo")?];

    let mut linked = Vec::new();
    let mut add = |name, varyings, vertex: &Part<'_>, fragment: &Part<'_>| {
        linked.push(
            link(name, language, varyings, vertex, fragment)
                .map_err(|e| Error::Shader(name.to_owned(), e.to_string()))?,
        );
        Ok(linked.len() - 1)
    };
    let full = Part { console: None, uniforms: 0, textures: &[], glue: glue!("full.vert.glsl") };
    let own = |uniforms, textures, glue| Part { console: None, uniforms, textures, glue };
    let sparkle = |vertex, fragment| {
        (
            Part {
                console: Some(vertex),
                uniforms: 3,
                textures: &["dust", "trace"],
                glue: concat!(
                    glue!("spline.glsl"),
                    glue!("trace_sparkles.glsl"),
                    glue!("swing.glsl"),
                    glue!("sparkle.vert.glsl")
                ),
            },
            Part { console: Some(fragment), uniforms: 0, textures: &[], glue: glue!("sparkle.frag.glsl") },
        )
    };
    let (quads, second) = (sparkle(&quads[0], &quads[1]), sparkle(&second[0], &second[1]));
    let programs = Programs {
        background: add(
            "background",
            1,
            &own(1, &[], glue!("background.vert.glsl")),
            &Part { console: Some(&background), ..own(5, &[], glue!("background.frag.glsl")) },
        )?,
        gradient: add("gradient", 1, &full, &own(3, &[], glue!("gradient.frag.glsl")))?,
        wave: add(
            "wave",
            0,
            &Part {
                console: Some(&wave[0]),
                ..own(
                    12 + MOVES,
                    &["net", "trace"],
                    concat!(
                        glue!("spline.glsl"),
                        glue!("trace_wave.glsl"),
                        glue!("swing.glsl"),
                        glue!("twist.glsl"),
                        glue!("wave.vert.glsl")
                    ),
                )
            },
            &Part { console: Some(&wave[1]), ..own(1, &[], glue!("wave.frag.glsl")) },
        )?,
        glare: add(
            "glare",
            1,
            &full,
            &own(4, &["background", "wave"], concat!(glue!("tone.glsl"), glue!("glare.frag.glsl"))),
        )?,
        spread_x: add(
            "spread_x",
            1,
            &full,
            &own(4, &["glare"], concat!(glue!("spread.glsl"), glue!("spread_x.frag.glsl"))),
        )?,
        spread_y: add(
            "spread_y",
            1,
            &full,
            &own(4, &["rows"], concat!(glue!("spread.glsl"), glue!("spread_y.frag.glsl"))),
        )?,
        glow: add(
            "glow",
            1,
            &full,
            &own(
                glow::LEVELS,
                &["levels"],
                concat!(glue!("border.glsl"), glue!("spread.glsl"), glue!("glow.frag.glsl")),
            ),
        )?,
        picture: add(
            "picture",
            1,
            &Part { uniforms: 2, glue: glue!("picture.vert.glsl"), ..full },
            &own(
                4,
                &["background", "wave", "glow"],
                concat!(glue!("border.glsl"), glue!("tone.glsl"), glue!("picture.frag.glsl")),
            ),
        )?,
        afterglow: add(
            "afterglow",
            1,
            &full,
            &own(5, &["before", "wave"], concat!(glue!("tone.glsl"), glue!("afterglow.frag.glsl"))),
        )?,
        picture_afterglow: add(
            "picture_afterglow",
            1,
            &Part { uniforms: 2, glue: glue!("picture.vert.glsl"), ..full },
            &own(
                7,
                &["background", "wave", "glow", "afterglow"],
                concat!("#define AFTERGLOW\n", glue!("border.glsl"), glue!("tone.glsl"), glue!("picture.frag.glsl")),
            ),
        )?,
        sparkles: [add("sparkles", 0, &quads.0, &quads.1)?, add("sparkles_glare", 0, &second.0, &second.1)?],
        // Separate variants leave the original passes and their uniform blocks untouched in silence.
        // Even an untaken branch can change rounding on the GPU. Keep the original music
        // programs and their small uniform blocks when there is no cover.
        music: {
            let mut pair = |monthly, gradient, prefix: &str, uniforms| -> Result<MusicBackground, Error> {
                let glue = |offset, source: &str| {
                    let colours = concat!(glue!("spline.glsl"), glue!("colors.glsl"));
                    format!("{prefix}#define MUSIC_COLOURS {offset}\n{colours}{source}")
                };
                let monthly = add(
                    monthly,
                    1,
                    &own(1, &[], glue!("background.vert.glsl")),
                    &Part {
                        console: Some(&background),
                        uniforms: 5 + uniforms,
                        textures: &[],
                        glue: &glue(5, glue!("background.frag.glsl")),
                    },
                )?;
                let gradient = add(
                    gradient,
                    1,
                    &full,
                    &Part {
                        console: None,
                        uniforms: 2 + uniforms,
                        textures: &[],
                        glue: &glue(2, glue!("gradient.frag.glsl")),
                    },
                )?;
                Ok(MusicBackground { monthly, gradient, uniforms })
            };
            [
                pair("music_background", "music_gradient", "", colors::UNIFORMS)?,
                pair("cover_background", "cover_gradient", "#define ALBUM_COVER\n", colors::WITH_COVER)?,
            ]
        },
    };
    Ok((linked, programs))
}

fn textures(assets: &Assets) -> Result<(Vec<Texture>, Textures), Error> {
    let mut list = Vec::new();
    for night in [false, true] {
        for month in 0..textures::MONTHS {
            list.push(textures::month(assets, month, night)?);
        }
    }
    let mut add = |texture| {
        list.push(texture);
        list.len() - 1
    };
    let fixed = |(width, height): (u32, u32)| Size::Fixed(width, height);
    let atlas = Size::Fixed(2 * glow::SIZE.0, glow::SIZE.1);
    let ids = Textures {
        months: 0,
        stripes: add(textures::stripes()),
        fresnel: add(textures::tga(assets, "textures/TGA/freslut1.tga", "fresnel", Wrap::Clamp)?),
        encode: add(textures::encode()),
        iridescent: add(textures::tga(assets, "particles/proc_iridescent.tga", "iridescent", Wrap::Mirror)?),
        net: add(textures::uploaded("net", POINTS as u32, STRANDS as u32)),
        trace: add(textures::uploaded("trace", trace::COLUMNS as u32, trace::ROWS as u32)),
        dust: add(textures::uploaded("dust", (DUST_TEXELS * DUST_PER_ROW) as u32, DUST_ROWS as u32)),
        background: add(textures::drawn("background", Size::Fixed(64, 32), Format::Rgba16F)),
        fine_background: add(textures::drawn("fine_background", Size::Fixed(256, 128), Format::Rgba16F)),
        wave: add(textures::drawn("wave", Size::Wave, Format::Rg8)),
        glare: add(textures::drawn("glare", fixed(glow::SIZE), Format::Rgba16F)),
        spread_x: add(textures::drawn("spread_x", atlas, Format::Rgba16F)),
        spread_y: add(textures::drawn("spread_y", atlas, Format::Rgba16F)),
        glow: add(textures::drawn("glow", fixed(glow::SIZE), Format::Rgba16F)),
        afterglow: ["afterglow_a", "afterglow_b"]
            .map(|name| add(textures::drawn(name, Size::Afterglow, Format::Rg16F))),
    };
    Ok((list, ids))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_that_does_not_exist_is_no_crash() {
        let matrix = std::array::from_fn(|i| [i as f32; 4]);
        assert_eq!(row(&matrix, "3]"), Some([3.0; 4]));
        for wrong in ["4]", "]", "", "!]", "-1]", "1", "1]]", "99999999999999999999]", "é]"] {
            assert_eq!(row(&matrix, wrong), None, "{wrong}");
        }
    }
}
