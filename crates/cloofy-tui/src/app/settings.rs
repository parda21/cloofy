//! The Settings page: moving through it, and what each change does right away.

use std::time::Duration;

use cloofy_core::{config, home::ShelfLayout};
use crossterm::event::{KeyCode, KeyEvent};

use super::{App, COVER_SIZE, Focus, ImageSlot};
use crate::{
    backend,
    colors::Colors,
    commands::Command,
    preferences::{AccentChoice, Setting},
    theme,
    views::{SettingsView, View},
};

impl App {
    pub fn is_demo(&self) -> bool {
        self.demo
    }

    /// Whether this terminal can show desktop notifications.
    pub fn can_notify(&self) -> bool {
        self.notifier.is_some()
    }

    /// Where settings are saved, with the home directory as `~`.
    pub fn config_path(&self) -> String {
        let path = self.paths.config_file();
        match std::env::var_os("HOME").and_then(|home| path.strip_prefix(home).ok().map(|p| p.to_owned())) {
            Some(relative) => format!("~/{}", relative.display()),
            None => path.display().to_string(),
        }
    }

    pub(super) fn open_settings(&mut self) {
        self.zen = false;
        if !matches!(self.view, View::Settings(_)) {
            let id = self.next_id();
            self.push_view(View::Settings(SettingsView::new(id, self.shown_settings())));
        }
        self.focus = Focus::Content;
    }

    /// The settings that mean something here; crossfade, say, only with a service that has it.
    fn shown_settings(&self) -> Vec<Setting> {
        let shown = |setting: &Setting| match setting {
            Setting::Crossfade => self.loader.services().into_iter().any(backend::supports_crossfade),
            Setting::UpdateCheck => self.offers(Command::Update),
            _ => true,
        };
        Setting::all().filter(shown).collect()
    }

    pub(super) fn on_settings_key(&mut self, key: KeyEvent) {
        let View::Settings(view) = &mut self.view else { return };
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => view.move_by(-1),
            KeyCode::Down | KeyCode::Char('j') => view.move_by(1),
            KeyCode::Home | KeyCode::Char('g') => view.move_by(isize::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => view.move_by(isize::MAX / 2),
            KeyCode::Left | KeyCode::Char('h') => {
                let setting = view.setting();
                self.change_setting(setting, false);
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter => {
                let setting = view.setting();
                self.change_setting(setting, true);
            }
            KeyCode::Esc => self.back(),
            _ => {}
        }
    }

    /// Moves `setting` to its next or previous choice, applies it and saves it.
    pub(super) fn change_setting(&mut self, setting: Setting, forward: bool) {
        self.prefs.step(setting, forward);
        match setting {
            Setting::Crossfade => {
                for player in self.players.values() {
                    player.set_crossfade(Duration::from_secs(self.prefs.crossfade));
                }
            }
            Setting::Normalize => {
                for player in self.players.values() {
                    player.set_normalize(self.prefs.normalize);
                }
            }
            Setting::HiddenShelves | Setting::ShelfOrder => self.arrange_homes(),
            Setting::Covers if self.prefs.covers => {
                if let Some(url) = self.now.track.as_ref().and_then(|t| t.cover_url.clone()) {
                    self.load_cover(url);
                }
            }
            Setting::Covers => self.drop_covers(),
            Setting::Images => self.set_image_protocol(self.prefs.images),
            Setting::Colors => {
                if let Some(colors) = &mut self.colors {
                    colors.set_choice(self.prefs.colors);
                }
                self.poll_colors();
            }
            Setting::Accent => self.show_accent(),
            Setting::Icons => crate::icons::init(self.prefs.icons.config()),
            Setting::PowerSaving => self.settings = self.prefs.apply(self.system_settings),
            Setting::Notifications => {}
            Setting::UpdateCheck => {
                if self.prefs.update_check && !self.demo {
                    self.check_for_update(false);
                }
            }
        }
        self.save_setting(setting);
    }

    /// Moves the accent to the color the setting, the cover or the palette gives it now. The
    /// cover's is tuned to the background here, so it follows a change of colors.
    pub(super) fn show_accent(&mut self) {
        let cover = self.cover_accent.map(theme::cover_accent);
        let color = self.prefs.accent.fixed().or(cover).unwrap_or(theme::palette().accent);
        if self.settings.low_power {
            self.accent.jump(color);
        } else {
            self.accent.set(color);
        }
    }

    /// Draws with new colors from the next frame on when they changed, by the setting, Omarchy's
    /// theme or `theme.toml`. The accent goes along where it comes from the palette, and the
    /// fixed ones adapt to a light background. Returns whether the colors changed.
    pub fn poll_colors(&mut self) -> bool {
        let Some(palette) = self.colors.as_mut().and_then(Colors::poll) else { return false };
        theme::set_palette(palette);
        self.show_accent();
        true
    }

    /// Whether the terminal told its colors, for the Terminal choice.
    pub fn knows_terminal_colors(&self) -> bool {
        self.colors.as_ref().is_some_and(Colors::knows_terminal)
    }

    /// Leaves the shelf titled `title` out of Home from now on, here and after a restart.
    pub(super) fn hide_shelf(&mut self, title: String) {
        let shelves = &mut self.prefs.shelves;
        if !shelves.hidden.iter().any(|hidden| ShelfLayout::same(hidden, &title)) {
            shelves.hidden.push(title.clone());
        }
        self.arrange_homes();
        if self.save_setting(Setting::HiddenShelves) {
            self.notice(format!("Hid “{title}” · Settings brings it back"));
        }
    }

    /// Shows the shelf titled `title` first on Home from now on, above those moved there
    /// before, or last, below them; here and after a restart.
    pub(super) fn move_shelf(&mut self, title: String, top: bool) {
        let shelves = &mut self.prefs.shelves;
        shelves.top.retain(|moved| !ShelfLayout::same(moved, &title));
        shelves.bottom.retain(|moved| !ShelfLayout::same(moved, &title));
        if top {
            shelves.top.insert(0, title.clone());
        } else {
            shelves.bottom.push(title.clone());
        }
        self.arrange_homes();
        // A setting that couldn't be saved says so instead.
        if self.save_setting(Setting::ShelfOrder) {
            let place = if top { "top" } else { "bottom" };
            self.notice(format!("Moved “{title}” to the {place} · Settings puts it back"));
        }
    }

    /// Arranges every Home shown, of every service, as the settings say: a title may be on
    /// more than one Home.
    fn arrange_homes(&mut self) {
        let layout = self.prefs.shelves.clone();
        for parked in self.parked.values_mut() {
            parked.arrange_home(&layout);
        }
        for view in std::iter::once(&mut self.view).chain(self.history.iter_mut()) {
            if let View::Home(home) = view {
                home.arrange(&layout);
            }
        }
    }

    /// Writes `setting` to the config file, and says so when that fails. The demo keeps
    /// changes until it closes. Returns whether the setting is kept.
    pub(super) fn save_setting(&mut self, setting: Setting) -> bool {
        if self.demo {
            return true;
        }
        let (key, value) = self.prefs.entry(setting);
        match config::store(&self.paths, key, value) {
            Ok(()) => true,
            Err(err) => {
                self.error(format!("{err:#}"));
                false
            }
        }
    }

    /// Loads the player's cover, unless cover art is off.
    pub(super) fn load_cover(&mut self, url: String) {
        if self.prefs.covers {
            self.loader.cover(url, COVER_SIZE);
        }
    }

    /// With cover art turned off: forgets every cover, here and in the terminal, and hands the
    /// memory back.
    fn drop_covers(&mut self) {
        for (_, slot) in self.images.drain() {
            if let ImageSlot::Ready(picture) = slot {
                self.terminal_out.extend(picture.terminal_delete());
            }
        }
        self.image_used.clear();
        self.prefetch.clear();
        if let Some(cover) = self.now.cover.take() {
            self.terminal_out.extend(cover.picture.terminal_delete());
        }
        if let Some(cover) = self.zen_cover.take() {
            self.terminal_out.extend(cover.picture.terminal_delete());
        }
        self.zen_cover_pending = None;
        self.cover_accent = None;
        if self.prefs.accent == AccentChoice::Cover {
            self.accent.set(theme::palette().accent);
        }
        crate::release_freed_memory();
    }
}
