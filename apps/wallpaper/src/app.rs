//! One controller/render thread. A latency signal is consumed exactly once per
//! Present. A slow or covered display never holds up the other displays.
use crate::{
    Result,
    activity::{self, Activity, Notifications},
    align,
    args::{Command, Size},
    assets,
    config::Config,
    cover::Reader,
    desktop::Desktop,
    display::{Display, Monitors},
    gaming::Gaming,
    gpu::{Gpu, Surface},
    import_ui,
    music::Music,
    pacing::{self, Animation},
    renderer::Renderer,
    settings_ui::{self, Action, Page},
    shows::{Layout, Show, Shows},
    stats::{self, Part, Stats, mark},
    tray::{self, MenuState, Tray},
    vblank::Refresh,
    win::{self, Event, Timer, Window},
};
use crosswave_assets::Assets;
use crosswave_core::{desk::Desk, displays, settings::Settings};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::Win32::Foundation::HANDLE;

const CHECK: Duration = Duration::from_secs(1);
/// The same while a game is open. Only a closed window matters then.
const AWAY: Duration = Duration::from_secs(2);
/// The same while nobody can see the wallpaper.
const REST: Duration = Duration::from_secs(60);
/// A display without an image for so long no longer sets the pace of the movement.
const STALLED: Duration = Duration::from_millis(100);

struct Output {
    overlay: Option<(Box<crosswave_ui::Overlay>, u64)>,
    region: [f32; 4],
    /// How much larger the wave is here than on a display of its own.
    enlarged: f32,
    surface: Surface,
    child: Option<Window>,
    active: bool,
    ready: bool,
    /// Whether it has an image yet. Without one, the desktop would be black for a moment when it is uncovered.
    shown: bool,
    /// When it got its last image.
    drawn: Option<Instant>,
    /// Images per second, or 0 if that is unknown.
    rate: u32,
    /// For a display that is slower than another one.
    refresh: Option<Refresh>,
    refreshed: bool,
    due: Instant,
    /// Whether the next image comes out of turn, to show new settings at once.
    early: bool,
    /// The user's limit, in images per second.
    cap: Option<f32>,
    /// The moment that its images show.
    clock: Animation,
    /// Which textures it draws into. Displays that look alike use the same.
    view: usize,
}

impl Output {
    /// What it waits for now: first for its own refresh if it has to, then for room for an image.
    fn next(&self) -> HANDLE {
        match &self.refresh {
            Some(refresh) if !self.refreshed => refresh.event().0,
            _ => self.surface.wait.0,
        }
    }

    fn signalled(&mut self) {
        if self.refresh.is_some() && !self.refreshed {
            self.refreshed = true;
        } else {
            self.ready = true;
        }
    }

    fn ready(&mut self) -> Result<bool> {
        if let Some(refresh) = &self.refresh
            && !self.ready
            && !self.refreshed
        {
            self.refreshed = refresh.event().ready()?;
            if !self.refreshed {
                return Ok(false);
            }
        }
        Ok(self.ready || self.surface.wait.ready()?)
    }
}

struct Graphics {
    // Drop back buffers before child windows, then renderer before device.
    outputs: Vec<Output>,
    shows: Shows,
    renderer: Renderer,
    gpu: Gpu,
    desktop: Option<Desktop>,
    displays: Vec<Display>,
    alignment: Option<align::Session>,
    desk: Option<Desk>,
    dirty: bool,
    music: Option<Box<Music>>,
    player: Option<Box<Reader>>,
}

impl Graphics {
    fn new(assets: &Assets, settings: &Settings) -> Result<Self> {
        let gpu = Gpu::new()?;
        let mut first = Show::new(assets, settings)?;
        let renderer = Renderer::new(&gpu.device, &gpu.context, &mut first.scene)?;
        let shows = Shows::new(first);
        Ok(Self {
            outputs: Vec::new(),
            shows,
            renderer,
            gpu,
            desktop: None,
            displays: Vec::new(),
            alignment: None,
            desk: None,
            dirty: true,
            music: None,
            player: None,
        })
    }

    fn sync(
        &mut self,
        preview: Option<&Window>,
        monitors: &mut Monitors,
        config: &Config,
        restart: bool,
    ) -> Result<Option<(Vec<settings_ui::Screen>, bool)>> {
        self.gpu.check()?;
        let displays = if let Some(window) = preview {
            let rect = window.client()?;
            if rect.right == 0 || rect.bottom == 0 {
                return Ok(None);
            }
            vec![Display::preview(rect)]
        } else {
            monitors.query()?
        };
        let connected = displays.iter().map(Into::into).collect();
        let displays: Vec<_> = displays.into_iter().filter(|d| displays::shown(&config.displays, &d.key)).collect();
        if self.displays != displays || !config.settings.seamless {
            self.alignment = None;
        }
        let desktop = if preview.is_some() || self.alignment.is_some() {
            None
        } else {
            Some(Desktop::find(self.desktop.filter(|_| !restart))?)
        };
        let live = self.outputs.iter().all(|o| o.child.as_ref().is_none_or(Window::alive));
        if !rebuild(restart, live, self.desktop, desktop) && self.displays == displays {
            if let Some(shell) = desktop {
                for (output, d) in self.outputs.iter().zip(&displays) {
                    if let Some(child) = &output.child {
                        shell.place(child, d)?;
                    }
                }
            }
            return Ok(Some((connected, false)));
        }
        self.outputs.clear();
        self.gpu.flush();
        self.desktop = desktop;
        self.displays = displays;
        for (i, d) in self.displays.iter().enumerate() {
            let child = if self.alignment.is_some() {
                Some(align::window(d, i == 0)?)
            } else {
                desktop.map(|shell| shell.create(d)).transpose()?
            };
            let window = child.as_ref().or(preview).ok_or("missing output window")?;
            let (width, height) = d.size();
            crate::log!("display {} {width}x{height} {} Hz, {:?} on {desktop:?}", d.id, d.hz, window.0);
            let surface = self
                .gpu
                .surface(window.0, width, height)
                .map_err(|e| format!("create swap chain for display {}: {e}", d.id))?;
            self.outputs.push(Output {
                overlay: self
                    .alignment
                    .as_ref()
                    .map(|a| surface.overlay(a.scale(i)).map(|o| (Box::new(o), 0)))
                    .transpose()?,
                region: [0., 0., 1., 1.],
                enlarged: 1.,
                surface,
                child,
                active: false,
                ready: false,
                shown: false,
                drawn: None,
                rate: d.hz,
                clock: Animation::default(),
                refresh: None,
                refreshed: false,
                due: Instant::now(),
                early: false,
                cap: None,
                view: 0,
            });
        }
        self.dirty = true;
        Ok(Some((connected, true)))
    }

    fn settings_changed(&mut self, config: &Config) -> Result<()> {
        let now = Instant::now();
        let fastest = self.displays.iter().map(|d| d.hz).max().unwrap_or_default();
        let panels = if config.settings.seamless {
            self.alignment
                .as_ref()
                .map_or_else(|| align::panels(&self.displays, &config.displays), align::Session::panels)
        } else {
            Vec::new()
        };
        self.desk = Desk::new(&panels, config.settings.render_scale);
        let screens = self.displays.iter().zip(&mut self.outputs).enumerate().map(|(i, (display, output))| {
            let mut settings = displays::settings_for(&config.displays, &display.key, &config.settings);
            let size = if let Some(desk) = self.desk {
                (output.region, output.enlarged) = (desk.region(panels[i]), desk.enlarged(panels[i]));
                settings.desk_delay = panels[i].delay;
                desk.picture
            } else {
                (output.region, output.enlarged) = ([0., 0., 1., 1.], 1.);
                display.size()
            };
            let cap = if self.alignment.is_some() { None } else { settings.frame_rate_cap().map(|cap| cap as f32) };
            let rate = pacing::rate(cap, display.hz);
            if cap != output.cap {
                (output.cap, output.rate) = (cap, rate);
            }
            if output.due > now {
                (output.due, output.early) = (now, true);
            }
            // Displays that are nearly as fast as the fastest need no help.
            let held = rate != 0 && rate == display.hz && display.hz * 5 < fastest * 4;
            if !held {
                output.refresh = None;
            } else if output.refresh.is_none() {
                output.refresh = Refresh::new(display)
                    .inspect_err(|e| crate::log!("display {}: cannot follow its refresh: {e}", display.id))
                    .ok();
            }
            (display.key.as_str(), size, settings)
        });
        let layout = Layout::new(&config.settings, screens);
        for (output, display) in self.outputs.iter_mut().zip(&self.displays) {
            output.view = layout.view(&display.key);
        }
        let sources = self.shows.configure(layout)?;
        self.renderer.remap(&self.shows, sources)?;
        self.dirty = false;
        Ok(())
    }

    fn activity(&mut self, paused: bool, detect: bool) {
        let covered = if !paused && detect { activity::coverage(&self.displays) } else { Vec::new() };
        let now = Instant::now();
        let visible = |i: usize| !(paused || covered.get(i).copied().unwrap_or(false));
        for (i, output) in self.outputs.iter_mut().enumerate() {
            let active = !output.shown || visible(i);
            if active != output.active {
                output.active = active;
                output.due = now;
                crate::log!("display {} {}", self.displays[i].id, if active { "resumed" } else { "paused" });
            }
        }
        let screens = self.outputs.iter().enumerate().map(|(i, o)| (o.view, o.active, visible(i)));
        if self.shows.activity(screens) {
            self.music.get_or_insert_default();
        } else {
            self.music = None;
        }
        let (player, covers) = self.shows.needs_player();
        if player || covers {
            self.player.take_if(|reader| reader.covers != covers);
            let reader = self.player.get_or_insert_with(|| Box::new(Reader::start(covers)));
            // A newly visible group may have missed the last event. A new reader does not know anything yet.
            if let Some(palette) = reader.current {
                self.shows.set_cover(palette);
            }
        } else {
            self.player = None;
            self.shows.set_playing(false);
        }
    }

    /// The display that sets the pace of the movement: the fastest that is getting images. Others may move the shows on to
    /// their own moments, but not past its next image, or the movement on the fastest one would be uneven.
    fn leader(&self, now: Instant) -> Option<usize> {
        let lives = |o: &Output| o.active && o.drawn.is_some_and(|at| now.duration_since(at) < STALLED);
        (0..self.outputs.len()).filter(|&i| lives(&self.outputs[i])).max_by_key(|&i| self.outputs[i].rate)
    }

    fn draw(&mut self, clock: &mut Animation) -> Result<bool> {
        let now = Instant::now();
        let leader = self.leader(now);
        let limit = leader.and_then(|i| {
            let rate = self.outputs[i].rate;
            self.outputs[i].clock.next(now, rate, pacing::beat(rate, self.displays[i].hz))
        });
        let pace = leader.map_or(0, |i| self.outputs[i].rate);
        let mut first = true;
        for (i, (output, display)) in self.outputs.iter_mut().zip(&self.displays).enumerate() {
            if !output.active || output.due > now || !output.ready()? {
                continue;
            }
            output.ready = false;
            output.refreshed = false;
            // Nobody can expect an image out of turn, so it shows the real time.
            let hz = if std::mem::take(&mut output.early) { 0 } else { pacing::beat(output.rate, display.hz) };
            output.clock.tick(now, hz);
            let dt = clock.follow(&output.clock, limit.filter(|_| leader != Some(i)));
            if dt > 0.0 || first && self.shows.needs_frame() {
                if let Some(reader) = &mut self.player {
                    self.shows.set_playing(reader.playing());
                    if reader.changed()
                        && let Some(palette) = reader.current
                    {
                        self.shows.set_cover(palette);
                    }
                }
                // Even covered displays get one initial picture. Wait for a live round before opening audio.
                if dt > 0.0
                    && let Some(music) = &mut self.music
                {
                    music.poll(now, &mut self.shows);
                    mark(Part::Sound);
                }
                self.shows.advance(dt, crate::clock::now());
                mark(Part::Motion);
            }
            let view = self.shows.layout.picture(output.view);
            let show = &mut self.shows.live[self.shows.layout.show(output.view)];
            self.renderer.region(&output.surface.target, &view, show, display.size(), output.region, pace)?;
            if let (Some(align), Some((overlay, revision)), Some(desk)) =
                (&self.alignment, &mut output.overlay, self.desk)
            {
                let history = show.timeline.as_deref().map(|history| (history, pace));
                align.draw(i, overlay, revision, desk, clock.seconds, history)?;
            }
            mark(Part::Picture);
            output.surface.present()?;
            stats::shown(display.id, output.rate, || output.surface.seen());
            if let Some(refresh) = &output.refresh {
                refresh.request();
            }
            output.shown = true;
            output.drawn = Some(now);
            let settings = view.settings;
            let calm = self.alignment.is_none() && settings.calm_frame_rate && show.scene.is_calm();
            let calm = calm.then(|| pacing::calm(display.hz, settings.pace() * output.enlarged)).flatten();
            let cap = [output.cap, calm].into_iter().flatten().reduce(f32::min);
            let rate = pacing::rate(cap, display.hz);
            // The first interval of another length begins with this image.
            let start = if rate == output.rate { output.due } else { now };
            output.due = pacing::next(start, now, cap, display.hz);
            output.rate = rate;
            first = false;
        }
        Ok(!first)
    }
}

/// A TaskbarCreated broadcast is authoritative even if Explorer recycled a
/// handle. Missing children can also precede the broadcast or occur alone.
fn rebuild(restart: bool, live: bool, old: Option<Desktop>, new: Option<Desktop>) -> bool {
    restart || !live || old != new
}

struct Host {
    graphics: Option<Graphics>,
    /// For the first graphics. Later ones read the file again, which may be a new one.
    assets: Option<Assets>,
    preview: Option<Window>,
    monitors: Monitors,
    config: Config,
    controller: windows::Win32::Foundation::HWND,
    editor: Option<settings_ui::Editor>,
    activity: Activity,
    gaming: Gaming,
    /// Whether a game is open, and everything that the wallpaper needs has been given back.
    away: bool,
    /// When files, displays and games were last looked at. `None` asks for another look.
    checked: Option<Instant>,
    /// Whether it was the turn of the games.
    turn: bool,
    animation: Animation,
    stats: Option<Stats>,
    layout: bool,
    coverage: bool,
    restart: bool,
    /// Whether the window for the PS3 update file is open.
    importing: Arc<AtomicBool>,
    screens: Vec<settings_ui::Screen>,
}

impl Host {
    fn command(&mut self, cmd: Command) -> bool {
        crate::log!("command {cmd:?}");
        match cmd {
            Command::Show => {}
            Command::Settings => self.open_settings(None),
            Command::About => self.open_settings(Some(Page::General)),
            Command::Assets => {
                // The next step makes everything again with the new data.
                self.graphics = None;
                self.assets = None;
                self.animation.stop();
            }
            Command::Pause => self.activity.manual = true,
            Command::Resume => {
                self.activity.manual = false;
                if self.away {
                    self.gaming.ignore(&self.config.settings);
                    self.checked = None;
                }
            }
            Command::Exit => return false,
            Command::Reload => self.reload(true),
        }
        self.coverage = true;
        true
    }

    fn open_settings(&mut self, page: Option<Page>) {
        self.editor_update();
        if let Some(editor) = &self.editor {
            return editor.activate(page);
        }
        self.reload(false);
        // Only the look of the window depends on the names, so a display that was just renamed can wait until now.
        self.monitors.refresh();
        self.layout = true;
        // Nothing has been drawn yet if a game was open from the start.
        if self.screens.is_empty()
            && let Ok(displays) = self.monitors.query()
        {
            self.screens = displays.iter().map(Into::into).collect();
        }
        let Config { settings, displays, path, .. } = &self.config;
        match settings_ui::Editor::open(self.controller, settings, displays, path, page.unwrap_or_default()) {
            Ok(editor) => {
                editor.screens(self.screens.clone());
                editor.can_align(!self.away && self.preview.is_none());
                self.editor = Some(editor);
            }
            Err(e) => crate::log!("settings: {e}"),
        }
    }

    /// Asks for another PS3 update file while the wave goes on.
    fn choose_firmware(&self) {
        if self.importing.swap(true, Ordering::AcqRel) {
            return import_ui::activate();
        }
        let (controller, importing) = (self.controller.0 as usize, self.importing.clone());
        let thread = std::thread::Builder::new().spawn(move || {
            match win::Com::init().map_err(Into::into).and_then(|_com| import_ui::run(None)) {
                Ok(true) => win::send(windows::Win32::Foundation::HWND(controller as _), Command::Assets),
                Ok(false) => {}
                Err(e) => crate::log!("import: {e}"),
            }
            importing.store(false, Ordering::Release);
        });
        if let Err(e) = thread {
            crate::log!("import: {e}");
            self.importing.store(false, Ordering::Release);
        }
    }

    /// Makes way for a game, or comes back after it.
    fn make_way(&mut self, tray: &mut Tray, notifications: &mut Notifications) {
        let away = self.preview.is_none() && self.gaming.check(&self.config.settings, Instant::now());
        if away == self.away {
            return;
        }
        self.away = away;
        if let Some(editor) = &self.editor {
            editor.can_align(!away && self.preview.is_none());
        }
        crate::log!("{}", if away { "suspended, a game is open" } else { "back, the game has been closed" });
        if away {
            self.graphics = None;
            self.animation.stop();
            win::shrink();
        } else {
            // A replacement display may use the same connector and desktop rectangle.
            self.monitors.refresh();
        }
        // Games open and close windows as well, which is not worth waking up for.
        notifications.watch(!away);
        tray.tip(if away { "Crosswave: suspended while a game is open" } else { "Crosswave" });
    }

    fn reload(&mut self, force: bool) {
        let result = self.config.reload(force);
        self.file_update(result);
    }

    fn flush(&mut self) {
        let result = self.config.flush();
        self.file_update(result);
    }

    fn file_update(&mut self, result: std::io::Result<bool>) {
        match result {
            Ok(true) => {
                crate::log!("settings loaded");
                if let Some(editor) = &self.editor {
                    editor.replace(&self.config.settings, &self.config.displays);
                }
                self.apply_settings();
            }
            Err(e) => crate::log!("settings.ini: {e}"),
            _ => {}
        }
    }

    fn apply_settings(&mut self) {
        self.coverage = true;
        // A display may have been switched on or off.
        self.layout = true;
        if let Some(g) = &mut self.graphics {
            // An external edit, including a changed set of active displays, supersedes a draft.
            g.alignment = None;
            // Wait for the new display list, so a hidden display never claims a show during the change.
            g.dirty = true;
        }
    }

    fn editor_update(&mut self) {
        let Some(update) = self.editor.as_ref().map(settings_ui::Editor::take) else { return };
        if let Some((settings, displays)) = update.changed
            && self.config.edit(settings, displays, Instant::now())
        {
            self.apply_settings();
        }
        if update.closed {
            self.editor = None;
            self.coverage = true;
        }
        if update.closed || !update.actions.is_empty() {
            self.flush();
        }
        for action in update.actions {
            match action {
                Action::Align => {
                    if let Some(g) = &mut self.graphics
                        && self.preview.is_none()
                        && !g.displays.is_empty()
                        && self.config.settings.seamless
                    {
                        g.alignment = Some(align::Session::new(&g.displays, &self.config.displays, &self.screens));
                        self.layout = true;
                    }
                }
                Action::ChooseFirmware => self.choose_firmware(),
                Action::OpenFile => {
                    if let Err(e) = settings_ui::open_path(&self.config.path) {
                        crate::log!("settings: {e}");
                    }
                }
            }
        }
    }

    fn alignment_input(&mut self, input: align::Input) {
        // Whoever has just switched to another program wants to stay there.
        let left = matches!(input, align::Input::Left);
        let Some(g) = &mut self.graphics else { return };
        let Some(session) = &mut g.alignment else { return };
        match session.input(input) {
            align::Response::Continue => return,
            align::Response::Changed => {
                g.dirty = true;
                return;
            }
            align::Response::Cancel => {}
            align::Response::Done => {
                let mut saved = self.config.displays.clone();
                session.save(&g.displays, &mut saved);
                self.config.edit(self.config.settings.clone(), saved, Instant::now());
                if let Some(editor) = &self.editor {
                    editor.replace(&self.config.settings, &self.config.displays);
                }
            }
        }
        g.alignment = None;
        self.layout = true;
        self.flush();
        if let Some(editor) = self.editor.as_ref().filter(|_| !left) {
            editor.activate(None);
        }
    }

    fn check_session(&mut self) {
        if self.activity.session_inactive()
            && let Some(g) = &mut self.graphics
            && g.alignment.is_some()
        {
            g.alignment = None;
            self.layout = true;
        }
    }

    fn events(&mut self, tray: &mut Tray) -> bool {
        for event in win::pump() {
            if self.away && !matches!(event, Event::Coverage | Event::Menu { .. }) {
                self.checked = None;
            }
            match event {
                Event::Align(input) => {
                    self.alignment_input(input);
                    continue;
                }
                Event::Editor => self.editor_update(),
                Event::Command(cmd) => {
                    if !self.command(cmd) {
                        return false;
                    }
                }
                Event::Menu { at, keyboard } => {
                    let folder = self.config.path.parent().map(Into::into).unwrap_or_default();
                    let state = MenuState { paused: self.activity.manual || self.away, folder, at, keyboard };
                    tray::menu(self.controller, state);
                }
                Event::Taskbar => {
                    tray.install();
                    self.restart = true;
                    self.layout = true;
                }
                Event::Layout => {
                    self.layout = true;
                    // Only a picture across displays needs their sizes, and asking for them takes long.
                    if self.config.settings.seamless {
                        self.monitors.refresh();
                        if let Some(g) = &mut self.graphics {
                            g.dirty = true;
                        }
                    }
                }
                Event::Coverage => self.coverage = true,
                Event::Power => self.activity.power(),
                Event::Display(off) => self.activity.screen_off = off,
                Event::Suspend(suspended) => {
                    self.activity.suspended = suspended;
                    self.animation.stop();
                    if !suspended {
                        self.activity.power();
                        self.activity.query_session();
                        self.layout = true;
                    }
                }
                Event::Session(kind) => {
                    self.activity.session(kind);
                    self.layout = true;
                }
            }
            // Done may already be next in the queue, before the layout is rebuilt.
            self.check_session();
            if self.activity.paused(&self.config.settings) {
                self.animation.stop();
            }
            self.coverage = true;
        }
        true
    }

    fn step(&mut self) -> Result<()> {
        let settings = &self.config.settings;
        if self.graphics.is_none() {
            let assets = self.assets.take().map_or_else(assets::load, Ok)?;
            self.graphics = Some(Graphics::new(&assets, settings)?);
            self.layout = true;
        }
        let Some(g) = &mut self.graphics else {
            return Ok(());
        };
        if self.layout {
            let found = g.sync(self.preview.as_ref(), &mut self.monitors, &self.config, self.restart)?;
            if let Some((screens, changed)) = found {
                if changed {
                    self.animation.stop();
                }
                if let Some(editor) = self.editor.as_ref().filter(|_| self.screens != screens) {
                    editor.screens(screens.clone());
                }
                self.screens = screens;
            }
            self.layout = false;
            self.restart = false;
            self.coverage = true;
        }
        if g.dirty {
            g.settings_changed(&self.config)?;
            self.coverage = true;
        }
        mark(Part::Displays);
        if self.coverage {
            let aligning = g.alignment.is_some();
            let paused = if aligning {
                self.activity.resting()
            } else {
                self.activity.paused(settings) || self.preview.as_ref().is_some_and(Window::minimized)
            };
            g.activity(paused, !aligning && self.preview.is_none() && settings.pause_when_covered);
            self.coverage = false;
            mark(Part::Windows);
        }
        // A covered display pauses right after its first image.
        self.coverage = g.outputs.iter().any(|o| !o.shown);
        let drawing = g.outputs.iter().any(|o| o.active);
        if !drawing {
            self.animation.stop();
        } else if g.draw(&mut self.animation)?
            && let Some(stats) = &mut self.stats
        {
            stats.frames += 1;
        }
        Ok(())
    }

    fn drive(&mut self, tray: &mut Tray, notifications: &mut Notifications) -> Result<()> {
        let timer = Timer::new()?;
        let mut retry = Instant::now();
        let mut waits = Vec::new();
        let mut indices = Vec::new();
        while self.events(tray) {
            mark(Part::Messages);
            if self.config.deadline().is_some_and(|at| at <= Instant::now()) {
                self.flush();
            }
            let resting = self.activity.resting() && notifications.session();
            let pause = match self.away {
                _ if resting => REST,
                true => AWAY,
                false => CHECK / 2,
            };
            let mut check = self.checked.map_or_else(Instant::now, |checked| checked + pause);
            if Instant::now() >= check {
                // Looking at all windows takes as long as an image on a fast display, and so do the other questions. So they
                // take turns, unless nothing is being drawn.
                let both = self.away || resting || self.checked.is_none();
                self.turn = !self.turn;
                if both || self.turn {
                    self.make_way(tray, notifications);
                    mark(Part::Windows);
                }
                if both || !self.turn {
                    self.reload(false);
                    mark(Part::Files);
                    notifications.poll_session(&mut self.activity);
                    self.check_session();
                    self.activity.power();
                    mark(Part::Power);
                    self.layout = true;
                    if !tray.added {
                        tray.install();
                    }
                    if let Some(stats) = self.stats.as_mut().filter(|_| self.checked.is_some()) {
                        stats.report()?;
                    }
                }
                let now = Instant::now();
                self.checked = Some(now);
                check = now + pause;
            }
            if !self.away
                && Instant::now() >= retry
                && let Err(e) = self.step()
            {
                // Device removed/reset, Explorer gone, or a transient display
                // change. Release all resources and retry without a spin loop.
                crate::log!("rebuilding graphics in one second: {e}");
                self.graphics = None;
                self.animation.stop();
                retry = Instant::now() + CHECK;
            }
            let now = Instant::now();
            let mut wake = self.config.deadline().unwrap_or(check).min(check);
            waits.clear();
            indices.clear();
            if let Some(g) = &self.graphics {
                for (i, o) in g.outputs.iter().enumerate().filter(|(_, o)| o.active) {
                    if o.due > now {
                        wake = wake.min(o.due);
                    } else if o.ready {
                        wake = now;
                    } else {
                        waits.push(o.next());
                        indices.push(i);
                    }
                }
            } else if !self.away {
                wake = wake.min(retry);
            }
            let free = timer.wait(&mut waits, wake)?;
            mark(Part::Waiting);
            if let Some(i) = free
                && let Some(g) = &mut self.graphics
            {
                g.outputs[indices[i]].signalled();
            }
        }
        crate::log!("shutting down");
        Ok(())
    }
}

pub fn run(assets: Option<Assets>, config: Config, window: Option<Size>, command: Command, stats: bool) -> Result<()> {
    let controller = Window::controller()?;
    let mut notifications = Notifications::new(controller.0);
    let mut tray = Tray::new(controller.0)?;
    let mut activity = Activity::default();
    activity.power();
    activity.query_session();
    let mut host = Host {
        graphics: None,
        assets,
        preview: window.map(Window::preview).transpose()?,
        monitors: Monitors::default(),
        config,
        controller: controller.0,
        editor: None,
        activity,
        gaming: Gaming::default(),
        away: false,
        checked: None,
        turn: false,
        animation: Animation::default(),
        stats: stats.then(Stats::new).transpose()?,
        layout: true,
        coverage: true,
        restart: false,
        importing: Arc::default(),
        screens: Vec::new(),
    };
    if host.command(command) {
        notifications.watch(host.preview.is_none());
        let result = host.drive(&mut tray, &mut notifications);
        host.editor_update();
        host.flush();
        result?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_restart_and_child_loss() {
        use windows::Win32::Foundation::HWND;
        // Opaque test identities. No shell calls or real window handles.
        let handle = |n: usize| HWND(n as *mut _);
        let mut shell = Desktop::test_shell(handle(1), Some(handle(2)));
        let initial = Some(shell);
        assert!(rebuild(false, true, None, initial));
        assert!(!rebuild(false, true, initial, initial));
        assert!(rebuild(true, true, initial, initial)); // TaskbarCreated, recycled handles
        assert!(rebuild(false, false, initial, initial)); // only the child was lost
        shell.view = None;
        assert!(rebuild(false, true, initial, Some(shell)));
        shell.view = Some(handle(3));
        assert!(rebuild(false, true, initial, Some(shell)));
        shell.parent = handle(4);
        assert!(rebuild(false, true, initial, Some(shell)));
        assert!(!rebuild(false, true, Some(shell), Some(shell)));
    }
}
