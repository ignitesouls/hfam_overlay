use std::{
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

use hudhook::ImguiRenderLoop;
use imgui::{FontConfig, FontId, FontSource, Ui};

use crate::{
    RENDERER_INITIALIZED, debug_log,
    overlay::{
        boss_panel::BossPanel,
        competition::CompetitionRuntime,
        config::{ConfigManager, HudConfig, RuntimeConfig},
        data::{AppState, create_state},
        hud::{self, HUD_FONT, HUD_FONT_SIZES, HudStatus, HudValues, format_igt, format_shards},
        icons::{LoadedIcon, load_png},
        input::InputController,
        layout::{
            OverlayLayout, header_clicked, normalize_swap_chain_framebuffer_scale,
            render_centered_line,
        },
        runtime::OverlayRuntime,
        style::{apply_common_config, apply_runtime_font_scale, apply_style_config},
        torrent,
        view_model::OverlayViewModel,
    },
    util::{debug::attach_console, introspection::get_dll_directory},
};

/// The HUD's status line: the most important thing to know about the connection.
fn hud_status(
    config_error: bool,
    competition_error: bool,
    has_competition: bool,
    site_connected: Option<bool>,
) -> HudStatus {
    if config_error {
        HudStatus::SettingsError
    } else if competition_error || !has_competition {
        HudStatus::NoOverlayFile
    } else {
        match site_connected {
            Some(true) => HudStatus::Connected,
            Some(false) => HudStatus::NotConnected,
            None => HudStatus::Connecting,
        }
    }
}

/// The HUD font at each size in HUD_FONT_SIZES. ImGui's `FontId` is a pointer,
/// which Rust won't let cross threads by default; hudhook only hands the
/// overlay to its render thread, and the IDs are only ever used there, so it's
/// safe to mark them Send and Sync.
struct HudFonts(Vec<(f32, FontId)>);
unsafe impl Send for HudFonts {}
unsafe impl Sync for HudFonts {}

pub struct EROverlayUi {
    last_toggle_time: Instant,
    full_mode: bool,

    config: Option<Arc<RuntimeConfig>>,
    config_error: Option<String>,
    config_manager: ConfigManager,
    base_imgui_style: Option<imgui::Style>,

    input: InputController,

    state: Arc<RwLock<AppState>>,
    igt: Arc<RwLock<u32>>,
    boss_panel: BossPanel,
    runtime: OverlayRuntime,
    competition: CompetitionRuntime,
    startup_started: Instant,
    first_frame_logged: bool,
    corrected_framebuffer_scale: Option<[f32; 2]>,
    /// Why the overlay file (competition_config.toml) couldn't be used, if it couldn't.
    competition_error: Option<String>,
    /// Folder the DLL is in (the `data` folder with the pictures is inside it).
    dll_directory: PathBuf,
    /// The HUD's bold font (see overlay/hud.rs), once added to the font atlas.
    hud_fonts: Option<HudFonts>,
    /// The logo to the left of the HUD, once loaded.
    hud_logo: Option<LoadedIcon>,
    /// The Torrent icon, once loaded (see overlay/torrent.rs).
    torrent_icon: Option<LoadedIcon>,
}

impl EROverlayUi {
    pub fn new() -> Self {
        let startup_started = Instant::now();
        let dll_directory = get_dll_directory().unwrap_or_default();
        let config_path = dll_directory.join("overlay_config.toml");
        let (config_manager, config_error) = ConfigManager::new(config_path.clone());
        let config = config_manager.current();
        let console_requested = cfg!(debug_assertions)
            || config.as_ref().is_some_and(|config| config.common.console)
            || config_error.is_some();
        let console_ready = console_requested && attach_console();

        match &config_error {
            Some(error) => debug_log!("[hfam_overlay] ❌ Configuration unavailable: {error}"),
            None => debug_log!(
                "[hfam_overlay] ✅ Loaded configuration from '{}'",
                config_path.display()
            ),
        }
        debug_log!(
            "[hfam_overlay] Startup diagnostics: build={}, console_requested={}, console_ready={}, dll_directory='{}'",
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            console_requested,
            console_ready,
            dll_directory.display()
        );

        let input = InputController::new(config.as_deref());
        let boss_panel = BossPanel::load(&dll_directory, config.as_deref());
        let (competition, competition_error) = CompetitionRuntime::load(&dll_directory);
        if let Some(error) = &competition_error {
            debug_log!("[hfam_telemetry] Competition configuration unavailable: {error}");
        } else if competition.settings().is_some() {
            debug_log!("[hfam_telemetry] Competition configuration loaded");
        }
        debug_log!("[hfam_overlay] UI state constructed successfully");
        Self {
            last_toggle_time: Instant::now(),
            full_mode: false,
            config,
            config_error,
            config_manager,
            base_imgui_style: None,
            input,
            boss_panel,
            state: create_state(),
            igt: Arc::new(RwLock::new(0)),
            runtime: OverlayRuntime::new(),
            competition,
            startup_started,
            first_frame_logged: false,
            corrected_framebuffer_scale: None,
            competition_error,
            dll_directory,
            hud_fonts: None,
            hud_logo: None,
            torrent_icon: None,
        }
    }

    fn render_open(&mut self, ui: &Ui, model: &OverlayViewModel) {
        // With an overlay file, the HUD already shows the numbers; without one,
        // show the standalone lines (IGT, deaths...) above the boss list.
        if model.competition.is_none() {
            if let Some(title) = model.title {
                render_centered_line(ui, title);
            }
            for line in &model.lines {
                ui.text(line);
            }
        }

        // Only the top title strip collapses the expanded overlay. The old
        // estimated full-scorecard height extended into the first boss-region
        // row, so clicking that row could collapse the window instead.
        let header_h = ui.text_line_height_with_spacing() + 8.0;
        if header_clicked(ui, header_h) {
            let now = Instant::now();
            if now.duration_since(self.last_toggle_time) > Duration::from_millis(300) {
                self.full_mode = false;
                self.last_toggle_time = now;
                debug_log!("[hfam_overlay] Clicked header - collapsing overlay");
            }
        }

        let avail = ui.content_region_avail();
        let child = ui
            .child_window("BossListRegion")
            .size(avail)
            .border(false)
            .begin();

        if let Some(child_token) = child {
            self.boss_panel.render(ui, &self.state);
            child_token.end();
        }
    }

    fn hot_reload_ui_config(&mut self, imgui: &mut imgui::Context, now: Instant) {
        match self.config_manager.poll(now) {
            Ok(true) => {
                let Some(config) = self.config_manager.current() else {
                    return;
                };
                self.input.update_config(Some(config.as_ref()));
                if config.common.console {
                    attach_console();
                }

                if let Some(base_style) = self.base_imgui_style {
                    *imgui.style_mut() = base_style;
                }
                apply_style_config(imgui, config.as_ref());
                apply_runtime_font_scale(imgui, config.as_ref());
                self.config = Some(config);
                self.config_error = None;
                debug_log!(
                    "[hfam_overlay] Hot-reloaded overlay style, layout, text, timer, and input bindings"
                );
            }
            Ok(false) => {}
            Err(error) => {
                self.config_error = Some(error.clone());
                debug_log!(
                    "[hfam_overlay] UI config reload failed; keeping previous settings: {error}"
                );
            }
        }
    }
}

impl Default for EROverlayUi {
    fn default() -> Self {
        Self::new()
    }
}

impl ImguiRenderLoop for EROverlayUi {
    fn initialize(&mut self, imgui: &mut imgui::Context, ctx: &mut dyn hudhook::RenderContext) {
        RENDERER_INITIALIZED.store(true, std::sync::atomic::Ordering::Release);
        debug_log!(
            "[hfam_overlay] ✅ DX12 renderer initialized after {:.2?}; initializing overlay resources...",
            self.startup_started.elapsed()
        );
        self.base_imgui_style = Some(*imgui.style());

        if let Some(config) = &self.config {
            apply_style_config(imgui, config);
            apply_common_config(imgui, config);
            apply_runtime_font_scale(imgui, config);

            // Pictures are loaded once, here (a new picture file needs a game restart).
            if let Some(file) = &config.hud.logo {
                self.hud_logo = load_png(&self.dll_directory, file, ctx);
            }
            if let Some(file) = &config.torrent.icon {
                self.torrent_icon = load_png(&self.dll_directory, file, ctx);
            }
        } else {
            // No usable settings: keep ImGui's own font as the main font.
            imgui
                .fonts()
                .add_font(&[FontSource::DefaultFontData { config: None }]);
        }

        // The HUD's bold font. Added after the main font, so the main font stays the default.
        // The HUD font, once per size it's drawn at (hud.rs picks the closest).
        // Drawing each size from its own copy keeps small text sharp.
        let hud_fonts = HUD_FONT_SIZES
            .iter()
            .map(|&size| {
                let id = imgui.fonts().add_font(&[FontSource::TtfData {
                    data: HUD_FONT,
                    size_pixels: size,
                    config: Some(FontConfig {
                        pixel_snap_h: true,
                        ..FontConfig::default()
                    }),
                }]);
                (size, id)
            })
            .collect();
        self.hud_fonts = Some(HudFonts(hud_fonts));

        let flag_ids = self.boss_panel.flag_ids();
        debug_log!("[hfam_overlay] Loaded {} boss flags", flag_ids.len());
        self.competition.start(self.state.clone());
        self.runtime.start(
            self.state.clone(),
            self.igt.clone(),
            flag_ids,
            self.config_manager.shared(),
            2_008_021,
            100,
            self.competition.sender(),
            self.competition.settings().cloned(),
        );
        debug_log!("[hfam_overlay] Game monitor started successfully.");
    }

    fn before_render(&mut self, imgui: &mut imgui::Context, _ctx: &mut dyn hudhook::RenderContext) {
        let now = Instant::now();
        self.hot_reload_ui_config(imgui, now);
        if self.input.before_render(imgui, now) {
            debug_log!("[hfam_overlay] Simulated mouse click");
        }
    }

    fn render(&mut self, ui: &mut imgui::Ui) {
        let corrected_scale = normalize_swap_chain_framebuffer_scale(ui);
        if corrected_scale != self.corrected_framebuffer_scale {
            if let Some(reported) = corrected_scale {
                debug_log!(
                    "[hfam_overlay] Corrected framebuffer scale from {:.2}x{:.2} to 1x1; display size already uses DXGI swap-chain pixels",
                    reported[0],
                    reported[1]
                );
            }
            self.corrected_framebuffer_scale = corrected_scale;
        }

        if self.input.toggle_requested(ui) {
            self.full_mode = !self.full_mode;
            debug_log!("[hfam_overlay] full_mode toggled -> {}", self.full_mode);
        }

        let io = ui.io();
        let display = [io.display_size[0], io.display_size[1]];
        let model = {
            let state = self.state.read().ok();
            let in_game_time = self.igt.read().map(|value| *value).unwrap_or(0);
            let timer = self
                .config
                .as_ref()
                .map(|config| config.timer)
                .unwrap_or_default();
            let template = self
                .config
                .as_ref()
                .map(|config| config.overlay.display_text.as_str());
            if let Some(settings) = self.competition.settings() {
                OverlayViewModel::build_with_competition(
                    state.as_deref(),
                    in_game_time,
                    timer,
                    template,
                    settings,
                )
            } else {
                OverlayViewModel::build(state.as_deref(), in_game_time, timer, template)
            }
        };

        let layout = OverlayLayout::from_config(self.config.as_deref());
        let ([x, y], [width, height]) = layout.expanded_rect(display);

        if self.full_mode {
            ui.window("hfam_overlay")
                .position([x, y], imgui::Condition::Always)
                .size([width, height], imgui::Condition::Always)
                .flags(
                    imgui::WindowFlags::NO_TITLE_BAR
                        | imgui::WindowFlags::NO_RESIZE
                        | imgui::WindowFlags::NO_MOVE,
                )
                .build(|| {
                    if let Some(error) = &self.config_error {
                        let _color =
                            ui.push_style_color(imgui::StyleColor::Text, [1.0, 0.2, 0.2, 1.0]);
                        ui.text("Failed to load config:");
                        ui.text_wrapped(error);
                        return;
                    }
                    self.render_open(ui, &model);
                });

            if !self.first_frame_logged {
                debug_log!(
                    "[hfam_overlay] ✅ First overlay frame built: mode=expanded, display={:.0}x{:.0}, window_pos=({:.0}, {:.0}), window_size={:.0}x{:.0}",
                    display[0],
                    display[1],
                    x,
                    y,
                    width,
                    height
                );
                self.first_frame_logged = true;
            }
        }

        // The HUD: the scoreboard panel (see overlay/hud.rs).
        // It still shows (with default settings and "SETTINGS ERROR") if overlay_config.toml is broken.
        let default_hud = HudConfig::default();
        let hud_config = self
            .config
            .as_deref()
            .map_or(&default_hud, |config| &config.hud);
        if let Some(HudFonts(fonts)) = &self.hud_fonts {
            let values = {
                let state = self.state.read().ok();
                let state = state.as_deref();
                let in_game_time = self.igt.read().map(|value| *value).unwrap_or(0);
                let finish = state.and_then(|state| state.player_finish_igt_ms);
                let settings = self.competition.settings();
                let site_connected = state.and_then(|state| state.site_connected);
                let connected = settings.is_some() && site_connected == Some(true);
                // Team numbers come from the website, so they only show once it has answered.
                let team = |value: Option<String>| {
                    value
                        .filter(|_| connected)
                        .unwrap_or_else(|| "--".to_string())
                };
                HudValues {
                    seed_name: settings
                        .map_or_else(|| "HFaM".to_string(), |settings| settings.seed_name.clone()),
                    status: hud_status(
                        self.config_error.is_some(),
                        self.competition_error.is_some(),
                        settings.is_some(),
                        site_connected,
                    ),
                    your_igt: format_igt(finish.unwrap_or(u64::from(in_game_time))),
                    finished: finish.is_some(),
                    // The website's count once connected; until then, the Kindling in your inventory.
                    your_shards: state
                        .map_or(0, |state| {
                            if connected {
                                state.player_shard_count
                            } else {
                                state.key_item_quantity
                            }
                        })
                        .to_string(),
                    your_deaths: state.map_or(0, |state| state.death_count).to_string(),
                    team_shards: team(state.map(|state| {
                        format_shards(state.team_unique_shard_count, state.required_unique_shards)
                    })),
                    team_checks: team(state.map(|state| state.team_unique_check_count.to_string())),
                }
            };
            hud::draw(ui, fonts, self.hud_logo.as_ref(), hud_config, &values);

            if !self.first_frame_logged {
                debug_log!(
                    "[hfam_overlay] ✅ First HUD frame drawn: display={:.0}x{:.0}",
                    display[0],
                    display[1]
                );
                self.first_frame_logged = true;
            }
        }

        // The Torrent icon (and the testing lines, if turned on) goes on top of everything.
        if let Some(config) = self.config.as_deref() {
            let (block_id, boss_fight) = self
                .state
                .read()
                .map(|state| (state.current_block_id, state.boss_fight))
                .unwrap_or_default();
            torrent::draw(
                ui,
                self.torrent_icon.as_ref(),
                &config.torrent,
                block_id,
                boss_fight,
            );
        }
    }
}