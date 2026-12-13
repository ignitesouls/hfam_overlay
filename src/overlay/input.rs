//! The overlay's keys, from `[input]` in overlay_config.toml:
//!   toggle_full_mode  opens / closes the checks menu
//!   toggle_summary    switches the checks menu between the list and the summary
//!   toggle_speed      turns the faster game speed on/off (no key by default)
//!   click_action      clicks the mouse where the cursor is
//! A key can be a combination like "CTRL+F1": the last key is the one you
//! press, the others are held.

use std::time::{Duration, Instant};

use imgui::{Context, Key, MouseButton, Ui};

use crate::overlay::{config::RuntimeConfig, style::parse_key_combo};

pub struct InputController {
    toggle_full_mode: Option<Vec<Key>>,
    toggle_summary: Option<Vec<Key>>,
    toggle_speed: Option<Vec<Key>>,
    click_action: Option<Vec<Key>>,
    last_click_action: Instant,
}

/// True on the frame the combination is pressed: every key but the last held
/// down, and the last one just pressed (holding it doesn't repeat).
fn combo_pressed(ui: &Ui, keys: &[Key]) -> bool {
    let Some((&last, held)) = keys.split_last() else {
        return false;
    };
    held.iter().all(|&key| ui.is_key_down(key)) && ui.is_key_pressed_no_repeat(last)
}

/// A key setting turned into keys. A setting with no recognised key counts as unset.
fn parse_setting(setting: Option<&str>) -> Option<Vec<Key>> {
    setting.map(parse_key_combo).filter(|keys| !keys.is_empty())
}

impl InputController {
    pub fn new(config: Option<&RuntimeConfig>) -> Self {
        let mut controller = Self {
            toggle_full_mode: None,
            toggle_summary: None,
            toggle_speed: None,
            click_action: None,
            last_click_action: Instant::now(),
        };
        controller.update_config(config);
        controller
    }

    pub fn update_config(&mut self, config: Option<&RuntimeConfig>) {
        let Some(config) = config else {
            // overlay_config.toml couldn't be read: use the usual keys, so the
            // menu can still be opened to show what's wrong with the file.
            self.toggle_full_mode = parse_setting(Some("="));
            self.toggle_summary = parse_setting(Some("0"));
            self.toggle_speed = None;
            self.click_action = parse_setting(Some("-"));
            return;
        };
        let input = Some(&config.input);
        self.toggle_full_mode =
            parse_setting(input.and_then(|input| input.toggle_full_mode.as_deref()));
        self.toggle_summary =
            parse_setting(input.and_then(|input| input.toggle_summary.as_deref()));
        self.toggle_speed = parse_setting(input.and_then(|input| input.toggle_speed.as_deref()));
        self.click_action = parse_setting(input.and_then(|input| input.click_action.as_deref()));
    }

    pub fn before_render(&mut self, imgui: &mut Context, now: Instant) -> bool {
        let pressed = self
            .click_action
            .as_ref()
            .is_some_and(|keys| keys.iter().all(|&key| imgui.io().keys_down[key as usize]));
        if !pressed || now.duration_since(self.last_click_action) <= Duration::from_millis(200) {
            return false;
        }
        let io = imgui.io_mut();
        io.add_mouse_button_event(MouseButton::Left, true);
        io.add_mouse_button_event(MouseButton::Left, false);
        self.last_click_action = now;
        true
    }

    /// The open / close key was pressed this frame.
    pub fn toggle_requested(&self, ui: &Ui) -> bool {
        self.toggle_full_mode
            .as_deref()
            .is_some_and(|keys| combo_pressed(ui, keys))
    }

    /// The summary key was pressed this frame.
    pub fn summary_requested(&self, ui: &Ui) -> bool {
        self.toggle_summary
            .as_deref()
            .is_some_and(|keys| combo_pressed(ui, keys))
    }

    /// The game speed key was pressed this frame.
    pub fn speed_requested(&self, ui: &Ui) -> bool {
        self.toggle_speed
            .as_deref()
            .is_some_and(|keys| combo_pressed(ui, keys))
    }
}