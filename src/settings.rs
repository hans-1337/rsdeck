use crate::app::{App, Page};
use crate::engine::Shared;
use crate::model::*;
use crate::store;
use crate::widgets::*;
use eframe::egui::{Align, Button, ComboBox, Layout, Slider, Ui};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum SettingsPage {
    General,
    Sources,
    Storage,
}

#[derive(Clone, Copy, PartialEq)]
pub enum TimeUnit {
    Weeks,
    Months,
    Years,
}

impl TimeUnit {
    fn days(self) -> i64 {
        match self {
            TimeUnit::Weeks => 7,
            TimeUnit::Months => 30,
            TimeUnit::Years => 365,
        }
    }

    fn label(self) -> &'static str {
        match self {
            TimeUnit::Weeks => "weeks",
            TimeUnit::Months => "months",
            TimeUnit::Years => "years",
        }
    }
}

fn setting(ui: &mut Ui, name: &str, detail: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let room = ui.available_width();
        ui.vertical(|ui| {
            ui.set_width(room * 0.56);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(strong(name, 15.0));
            ui.label(muted(detail, 13.0));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
    ui.add_space(4.0);
}

fn size(bytes: u64) -> String {
    let kb = bytes as f64 / 1024.0;
    if kb < 1024.0 { format!("{kb:.0} KB") } else { format!("{:.1} MB", kb / 1024.0) }
}

impl App {
    pub(crate) fn settings(&mut self, ui: &mut Ui, s: &Shared, page: SettingsPage) {
        let mut v = s.settings.clone();
        match page {
            SettingsPage::General => self.general(ui, s, &mut v),
            SettingsPage::Sources => sources(ui, &mut v),
            SettingsPage::Storage => self.storage(ui, &mut v),
        }
        if v != s.settings {
            self.engine.update_settings(v);
        }
    }

    fn general(&mut self, ui: &mut Ui, s: &Shared, v: &mut Settings) {
        heading(ui, "General");
        card(ui, |ui| {
            setting(ui, "Open on the second monitor", "Takes effect the next time you start RSDeck.", |ui| {
                toggle(ui, &mut v.second_monitor);
            });
            setting(ui, "Champion backgrounds", "Artwork of your best or current champion behind the pages.", |ui| {
                toggle(ui, &mut v.backdrop);
            });
            setting(ui, "Live game layout", "Move or hide panels for Normal, ARAM and Arena.", |ui| {
                if ui.button("Arrange panels").clicked() {
                    self.review = None;
                    self.page = Page::Live;
                    self.editing = true;
                }
            });
        });
        card(ui, |ui| {
            let options = [
                (Performance::Smooth, "Smooth".into()),
                (Performance::Balanced, "Balanced".into()),
                (Performance::Saver, "Battery saver".into()),
            ];
            setting(ui, "Performance", "Lower settings update less often and drop the backgrounds, to save power.", |ui| {
                segmented(ui, &mut v.performance, &options);
            });
            let draft = self.dpi_draft.get_or_insert(v.dpi);
            ui.horizontal(|ui| {
                let room = ui.available_width();
                ui.vertical(|ui| {
                    ui.set_width(room * 0.56);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(strong("Display scale", 15.0));
                    ui.label(muted("Fixed zoom for the whole app. Drag, then Apply.", 13.0));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let changed = (*draft - v.dpi).abs() > 0.001;
                    if ui.add_enabled(changed, Button::new("Apply")).clicked() {
                        v.dpi = *draft;
                    }
                    ui.spacing_mut().slider_width = 130.0;
                    ui.add(Slider::new(draft, 0.6..=1.6).step_by(0.05).custom_formatter(|n, _| format!("{:.0}%", n * 100.0)));
                });
            });
            ui.add_space(4.0);
        });
        card(ui, |ui| {
            setting(ui, "Import runes when you lock in", "In ARAM, each time your champion changes. Replaces only the page named RSDeck.", |ui| {
                toggle(ui, &mut v.auto_import);
            });
            setting(ui, "Prefer runes for your lane matchup", "Used when the page has at least 200 games.", |ui| {
                toggle(ui, &mut v.matchup_runes);
            });
        });
        let account = s.account.as_ref().map_or("Not signed in".to_owned(), |a| format!("Signed in as {} on {}", a.name, a.region));
        let patch = s.dd.as_ref().map_or(String::new(), |d| format!(" · Game data {}", d.version));
        ui.label(muted(format!("{account}{patch}"), 13.0));
        ui.label(muted("RSDeck isn't endorsed by Riot Games.", 13.0));
    }

    fn storage(&mut self, ui: &mut Ui, v: &mut Settings) {
        heading(ui, "Storage");
        if self.usage.is_none_or(|u| u.0.elapsed() > Duration::from_secs(5)) {
            self.usage = Some((Instant::now(), store::usage()));
        }
        let used = self.usage.map(|u| u.1).unwrap_or_default();
        card_cols(ui, &[1.0, 1.0], |c| {
            tile(&mut c[0], "Matches", &size(used.matches), &format!("{} saved", used.match_count));
            tile(&mut c[1], "Cache", &size(used.images + used.builds), "Downloads again when needed");
        });
        card(ui, |ui| {
            setting(ui, "Save match details", "Needed for the map, gold chart, ratings and your strong sides.", |ui| {
                toggle(ui, &mut v.save_details);
            });
            setting(ui, "Include ARAM, Arena and other modes", "When off, details are saved for Summoner's Rift only.", |ui| {
                toggle(ui, &mut v.other_modes);
            });
            let detail = "Older details are deleted right away and can't be downloaded again. Results and KDA always stay.";
            setting(ui, "Keep details for", detail, |ui| {
                let options = [(50, "50".into()), (200, "200".into()), (500, "500".into()), (0, "All matches".into())];
                segmented(ui, &mut v.keep_matches, &options);
            });
        });
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(strong("Clear old matches", 15.0));
            ui.label(muted("Removes saved match reviews older than this. Your results and KDA always stay.", 13.0));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(strong("Keep the last", 14.0));
                ui.spacing_mut().slider_width = 150.0;
                ui.add(Slider::new(&mut self.clear_n, 1..=12));
                ComboBox::from_id_salt("clear-unit").selected_text(self.clear_unit.label()).show_ui(ui, |ui| {
                    for unit in [TimeUnit::Weeks, TimeUnit::Months, TimeUnit::Years] {
                        ui.selectable_value(&mut self.clear_unit, unit, unit.label());
                    }
                });
                if ui.button("Clear older").clicked() {
                    let cutoff = chrono::Utc::now().timestamp() - self.clear_n as i64 * self.clear_unit.days() * 86_400;
                    self.engine.clear_matches_before(cutoff);
                    self.usage = None;
                }
            });
        });
        card(ui, |ui| {
            setting(ui, "Refresh builds after", "A new patch always refreshes them.", |ui| {
                segmented(ui, &mut v.build_days, &[(1, "1 day".into()), (3, "3 days".into()), (7, "7 days".into())]);
            });
        });
        ui.horizontal(|ui| {
            if ui.button("Open folder").clicked()
                && let Ok(dir) = store::league_dir()
            {
                let _ = std::process::Command::new("explorer").arg(dir).spawn();
            }
            if ui.button("Clear cache").on_hover_text("Builds and images. They download again when needed; matches stay.").clicked() {
                self.engine.clear_cache();
                self.usage = None;
            }
        });
        ui.label(muted("Everything is in Documents\\.rsdeck\\league.", 13.0));
    }
}

fn sources(ui: &mut Ui, v: &mut Settings) {
    heading(ui, "Data sources");
    card(ui, |ui| {
        let detail = match v.players {
            Source::Client => "Rank, recent games, and strong and weak sides, read from your League client.",
            Source::Opgg => "Rank and season champions, looked up over the internet. Sends the other players' Riot IDs. No strong or weak sides.",
            Source::Off => "Players in your game aren't looked up.",
        };
        setting(ui, "Players in your game", detail, |ui| {
            let options = [(Source::Client, "Local".into()), (Source::Opgg, "Internet".into()), (Source::Off, "Off".into())];
            segmented(ui, &mut v.players, &options);
        });
    });
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(strong("Builds and guides", 15.0));
        ui.label(muted("Looked up over the internet. Turn off anything you don't want fetched or shown in a live game.", 13.0));
        ui.add_space(8.0);
        setting(ui, "Builds", "Item paths, skill order and your record.", |ui| {
            toggle(ui, &mut v.builds);
        });
        setting(ui, "Runes", "Rune pages and one-click import.", |ui| {
            toggle(ui, &mut v.runes);
        });
        setting(ui, "Matchups", "Lane advice and your hardest and easiest lanes.", |ui| {
            toggle(ui, &mut v.matchups);
        });
    });
    card(ui, |ui| {
        setting(ui, "Your matches and rank", "Read from your League client while it's open.", |ui| {
            ui.label(strong("Local", 13.0));
        });
        setting(ui, "Champions, items and images", "Riot's public game data.", |ui| {
            ui.label(strong("Internet", 13.0));
        });
    });
}
