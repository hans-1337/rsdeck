use crate::db::Db;
use crate::ddragon::DDragon;
use crate::insight::Baseline;
use crate::model::*;
use crate::opgg::{self, Meta};
use crate::review::Detail;
use crate::riot::{self, Account, Lcu};
use crate::store;
use eframe::egui;
use reqwest::blocking::Client;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const MIN_MATCHUP_SAMPLE: u32 = 200;

#[derive(Clone)]
pub struct Notice {
    pub text: String,
    pub ok: bool,
    pub at: Instant,
}

#[derive(Clone, Default)]
pub struct Shared {
    pub demo: bool,
    pub dd: Option<Arc<DDragon>>,
    pub meta: Arc<Meta>,
    pub data_error: Option<String>,
    pub lcu: Option<Lcu>,
    pub account: Option<Account>,
    pub game: Option<Game>,
    pub opponent_pick: Option<u32>,
    pub manual_import: bool,
    pub builds: HashMap<BuildKey, Load<Arc<Build>>>,
    pub augments: HashMap<u32, Load<Arc<Vec<Augment>>>>,
    pub profiles: HashMap<String, Load<Profile>>,
    pub matches: Arc<Vec<MatchRow>>,
    pub ranks: Arc<Vec<RankSnapshot>>,
    pub my_puuid: String,
    /// The top champion and total mastery score, for the profile header.
    pub mastery: Option<(u32, u32)>,
    pub details: Arc<Vec<Detail>>,
    pub baseline: Arc<Baseline>,
    pub downloads_left: usize,
    pub settings: Settings,
    pub notice: Option<Notice>,
}

impl Shared {
    pub fn build(&self, key: BuildKey) -> Option<&Arc<Build>> {
        self.builds.get(&key)?.ready()
    }

    /// The matchup page wins only when enough games back it up.
    pub fn best_page(&self, mode: Mode, champ: u32, role: Role, versus: Option<u32>) -> Option<(BuildKey, RunePage)> {
        let page = |key| Some((key, self.build(key)?.runes.first()?.clone()));
        if mode == Mode::Aram {
            return page(BuildKey::aram(champ));
        }
        versus
            .filter(|_| self.settings.matchup_runes)
            .and_then(|v| page(BuildKey { mode: Mode::Rift, champ, role, versus: Some(v) }))
            .filter(|(_, p)| p.sample.play >= MIN_MATCHUP_SAMPLE)
            .or_else(|| page(BuildKey { mode: Mode::Rift, champ, role, versus: None }))
    }
}

pub struct Engine {
    shared: Mutex<Shared>,
    web: Client,
    local: Client,
    ctx: egui::Context,
    loading_details: AtomicBool,
    demo_scene: String,
}

impl Engine {
    pub fn start(ctx: egui::Context, demo: bool, scene: String) -> anyhow::Result<Arc<Self>> {
        if !demo {
            store::migrate()?;
        }
        let settings: Settings =
            if demo { Settings::default() } else { store::load_json("settings.json", None).unwrap_or_default() };
        let engine = Arc::new(Engine {
            shared: Mutex::new(Shared { demo, settings, ..Default::default() }),
            web: Client::builder().timeout(Duration::from_secs(20)).build()?,
            loading_details: AtomicBool::new(false),
            local: riot::loopback_client()?,
            demo_scene: scene,
            ctx,
        });
        let worker = engine.clone();
        std::thread::spawn(move || worker.run());
        Ok(engine)
    }

    pub fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn notify(&self, text: impl Into<String>, ok: bool) {
        self.lock().notice = Some(Notice { text: text.into(), ok, at: Instant::now() });
        self.ctx.request_repaint();
    }

    pub fn update_settings(self: &Arc<Self>, settings: Settings) {
        let (old, lcu, demo) = {
            let mut s = self.lock();
            let old = std::mem::replace(&mut s.settings, settings.clone());
            if old.players != settings.players {
                s.profiles.clear();
            }
            (old, s.lcu.clone(), s.demo)
        };
        if demo {
            return;
        }
        let kept = |s: &Settings| (s.keep_matches, s.save_details, s.other_modes);
        if kept(&old) != kept(&settings) {
            self.refresh_details(lcu);
        }
        if old.image_mb != settings.image_mb {
            std::thread::spawn(move || store::trim_images(settings.image_mb));
        }
        if let Err(e) = store::save_json("settings.json", &settings) {
            self.notify(format!("Settings were not saved: {e}"), false);
        }
    }

    /// Deletes saved match reviews older than the cutoff. Results and KDA in the database stay.
    pub fn clear_matches_before(self: &Arc<Self>, cutoff: i64) {
        let ids: Vec<i64> = { self.lock().matches.iter().filter(|m| m.ts < cutoff).map(|m| m.id).collect() };
        ids.iter().for_each(|id| store::delete_match(*id));
        let mut left = self.lock().details.to_vec();
        let before = left.len();
        left.retain(|d| !ids.contains(&d.id));
        if left.len() != before {
            self.set_details(left);
        }
        let n = ids.len();
        self.notify(format!("Cleared {n} older {}", if n == 1 { "match" } else { "matches" }), true);
    }

    /// Turns the built-in demo data on or off while the app runs.
    pub fn set_demo(self: &Arc<Self>, on: bool) {
        self.lock().demo = on;
        self.ctx.request_repaint();
    }

    pub fn clear_cache(&self) {
        let (text, ok) = match store::clear_cache() {
            Ok(()) => ("Images and builds cleared".to_owned(), true),
            Err(e) => (format!("Some files couldn't be deleted: {e}"), false),
        };
        self.notify(text, ok);
    }

    pub fn ensure_build(self: &Arc<Self>, key: BuildKey) {
        let (dd, days) = {
            let mut s = self.lock();
            let Some(dd) = s.dd.clone() else { return };
            if !(s.settings.builds || s.settings.runes || s.settings.matchups) || s.builds.contains_key(&key) {
                return;
            }
            s.builds.insert(key, Load::Pending);
            (dd, s.settings.build_days)
        };
        let me = self.clone();
        std::thread::spawn(move || {
            let result = match opgg::load_build(&me.web, &dd, key, days_long(days)) {
                Ok(b) => Load::Ready(Arc::new(b)),
                Err(e) => Load::Failed(format!("{e:#}")),
            };
            me.lock().builds.insert(key, result);
            me.ctx.request_repaint();
        });
    }

    pub fn retry_build(self: &Arc<Self>, key: BuildKey) {
        self.lock().builds.remove(&key);
        self.ensure_build(key);
    }

    pub fn ensure_augments(self: &Arc<Self>, champ: u32) {
        let (dd, days) = {
            let mut s = self.lock();
            let Some(dd) = s.dd.clone() else { return };
            if !s.settings.builds || s.augments.contains_key(&champ) {
                return;
            }
            s.augments.insert(champ, Load::Pending);
            (dd, s.settings.build_days)
        };
        let me = self.clone();
        std::thread::spawn(move || {
            let result = match opgg::load_augments(&me.web, &dd, champ, days_long(days)) {
                Ok(a) => Load::Ready(Arc::new(a)),
                Err(e) => Load::Failed(format!("{e:#}")),
            };
            me.lock().augments.insert(champ, result);
            me.ctx.request_repaint();
        });
    }

    pub fn import(self: &Arc<Self>, page: RunePage, title: String) {
        let lcu = {
            let mut s = self.lock();
            s.manual_import = true;
            s.lcu.clone()
        };
        let Some(lcu) = lcu else {
            self.notify("Open the League client to import runes", false);
            return;
        };
        let me = self.clone();
        std::thread::spawn(move || me.import_now(&lcu, &page, &title));
    }

    fn import_now(&self, lcu: &Lcu, page: &RunePage, title: &str) {
        match lcu.import_runes(page, title) {
            Ok(()) => self.notify(format!("Runes imported: {title}"), true),
            Err(e) => self.notify(format!("{e:#}"), false),
        }
    }

    fn load_static(&self) {
        if self.lock().dd.is_none() {
            match DDragon::load(&self.web) {
                Ok(dd) => {
                    let mut s = self.lock();
                    s.dd = Some(Arc::new(dd));
                    s.data_error = None;
                }
                Err(e) => self.lock().data_error = Some(format!("{e:#}")),
            }
            self.ctx.request_repaint();
        }
        let (dd, missing, days) = {
            let s = self.lock();
            (s.dd.clone(), s.settings.builds && s.meta.is_empty(), s.settings.build_days)
        };
        if let (Some(dd), true) = (dd, missing)
            && let Ok(meta) = opgg::load_meta(&self.web, &dd, days_long(days))
        {
            self.lock().meta = Arc::new(meta);
        }
    }

    fn run(self: Arc<Self>) {
        store::trim_images(self.lock().settings.image_mb);
        let mut db = match Db::open() {
            Ok(db) => Some(db),
            Err(e) => {
                self.notify(format!("Stats database unavailable: {e:#}"), false);
                None
            }
        };
        let reload = |me: &Arc<Self>, db: &Option<Db>| {
            if !me.lock().demo
                && let Some(db) = db
                && let Some(puuid) = db.last_account()
            {
                me.publish_stats(db, &puuid);
                me.refresh_details(None);
            }
        };
        reload(&self, &db);
        let mut last_phase = String::new();
        let mut last_sync: Option<Instant> = None;
        let mut imported: Option<BuildKey> = None;
        let mut static_try: Option<Instant> = None;
        let mut was_demo = false;

        loop {
            let need_static = {
                let s = self.lock();
                s.dd.is_none() || (s.settings.builds && s.meta.is_empty())
            };
            if need_static && static_try.is_none_or(|t| t.elapsed() > Duration::from_secs(15)) {
                self.load_static();
                static_try = Some(Instant::now());
            }

            if self.lock().demo {
                if !was_demo {
                    let scene = self.demo_scene.clone();
                    let mut s = self.lock();
                    crate::demo::fill_stats(&mut s);
                    crate::demo::fill_game(&mut s, &scene);
                    was_demo = true;
                }
                self.follow_game();
                if let Some(g) = self.lock().game.as_mut().filter(|g| g.stage == Stage::Live) {
                    g.time += 1.0;
                }
                self.ctx.request_repaint();
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            if was_demo {
                was_demo = false;
                {
                    let mut s = self.lock();
                    s.game = None;
                    s.profiles.clear();
                    s.builds.clear();
                    s.opponent_pick = None;
                }
                reload(&self, &db);
                (last_phase, last_sync, imported) = (String::new(), None, None);
            }

            let known = self.lock().lcu.clone();
            let (lcu, phase) = match known.and_then(|l| l.phase().ok().map(|p| (l, p))) {
                Some((l, p)) => (Some(l), p),
                None => {
                    last_sync = None;
                    let fresh = Lcu::connect(&self.local);
                    let phase = fresh.as_ref().and_then(|l| l.phase().ok()).unwrap_or_default();
                    (fresh, phase)
                }
            };
            {
                let mut s = self.lock();
                if lcu.is_none() {
                    s.account = None;
                }
                s.lcu = lcu.clone();
            }

            if let Some(lcu) = &lcu {
                let idle = !matches!(phase.as_str(), "ChampSelect" | "GameStart" | "InProgress" | "Reconnect");
                let due = last_sync.is_none_or(|t| t.elapsed() > Duration::from_secs(120)) || phase != last_phase;
                let signed_out = self.lock().account.is_none();
                if signed_out && let Ok(account) = lcu.account() {
                    let mastery = lcu.mastery();
                    let mut s = self.lock();
                    s.account = Some(account);
                    s.mastery = mastery;
                }
                let account = self.lock().account.clone();
                if let (true, true, Some(db), Some(account)) = (idle, due, &mut db, account) {
                    self.sync_stats(lcu, db, &account.puuid);
                    self.refresh_details(Some(lcu.clone()));
                    last_sync = Some(Instant::now());
                }
            }

            let game = self.read_game(lcu.as_ref(), &phase);
            {
                let mut s = self.lock();
                let playing = matches!(phase.as_str(), "GameStart" | "InProgress" | "Reconnect");
                if !playing && last_phase != phase {
                    s.manual_import = false;
                    s.opponent_pick = None;
                    imported = None;
                }
                s.game = game;
            }
            last_phase = phase;
            self.follow_game();
            if let Some(lcu) = &lcu {
                self.auto_import(lcu, &mut imported);
            }

            self.ctx.request_repaint();
            let (active, (busy, idle)) = {
                let s = self.lock();
                (s.game.is_some(), s.settings.performance.poll())
            };
            std::thread::sleep(Duration::from_millis(if active { busy } else { idle }));
        }
    }
    fn read_game(&self, lcu: Option<&Lcu>, phase: &str) -> Option<Game> {
        let (dd, meta) = {
            let s = self.lock();
            (s.dd.clone()?, s.meta.clone())
        };
        let mut game = match phase {
            "ChampSelect" => {
                let lcu = lcu?;
                let mut game = lcu.champ_select().ok()?;
                game.mode = lcu.mode();
                if game.mode == Mode::Aram {
                    game.pool.extend(lcu.champion_cards());
                    // Nothing is locked in ARAM: whoever you hold when time runs out is your pick.
                    game.locked_in = game.me().is_some_and(|p| p.champ != 0);
                }
                let taken: Vec<u32> = game.players.iter().map(|p| p.champ).collect();
                let mut seen = Vec::new();
                game.pool.retain(|c| !taken.contains(c) && !seen.contains(c) && { seen.push(*c); true });
                game
            }
            "GameStart" | "InProgress" | "Reconnect" | "" => riot::live_game(&self.local, &dd).ok()?,
            _ => return None,
        };
        if game.mode == Mode::Rift {
            assign_roles(&mut game.players, &meta);
        }
        Some(game)
    }

    fn follow_game(self: &Arc<Self>) {
        let (keys, lookups, lcu, source, region) = {
            let mut s = self.lock();
            let Some(game) = &s.game else { return };
            let me = game.me().filter(|p| p.champ != 0);
            let mut keys = Vec::new();
            match game.mode {
                Mode::Rift => {
                    if let Some((champ, role)) = me.and_then(|p| Some((p.champ, p.role?))) {
                        let overall = BuildKey { mode: Mode::Rift, champ, role, versus: None };
                        keys.push(overall);
                        if let Some(enemy) = game.lane_opponent(s.opponent_pick) {
                            keys.push(BuildKey { versus: Some(enemy.champ), ..overall });
                        }
                    }
                }
                Mode::Aram => {
                    let all = game.players.iter().map(|p| p.champ).chain(game.pool.iter().copied());
                    keys.extend(all.filter(|c| *c != 0).map(BuildKey::aram));
                }
                Mode::Arena | Mode::Other => {}
            }
            let mut lookups = Vec::new();
            if game.stage == Stage::Live && s.settings.players != Source::Off {
                let others = game.players.iter().filter(|p| !p.me);
                for p in others {
                    if let Some(id) = p.riot_id().filter(|id| !s.profiles.contains_key(id)) {
                        lookups.push((id, p.name.clone(), p.tag.clone()));
                    }
                }
            }
            let lcu = s.lcu.clone();
            if lcu.is_none() {
                lookups.clear();
            }
            for (id, ..) in &lookups {
                s.profiles.insert(id.clone(), Load::Pending);
            }
            let region = s.account.as_ref().map(|a| a.region.clone()).unwrap_or_default();
            (keys, lookups, lcu, s.settings.players, region)
        };
        keys.into_iter().for_each(|key| self.ensure_build(key));
        if let Some(lcu) = lcu.filter(|_| !lookups.is_empty()) {
            let me = self.clone();
            std::thread::spawn(move || {
                for (id, name, tag) in lookups {
                    let found = match source {
                        Source::Opgg => opgg::fetch_profile(&me.web, &name, &tag, &region),
                        _ => lcu.profile(&name, &tag),
                    };
                    let result = match found {
                        Ok(p) => Load::Ready(p),
                        Err(e) => Load::Failed(format!("{e:#}")),
                    };
                    me.lock().profiles.insert(id, result);
                    me.ctx.request_repaint();
                }
            });
        }
    }

    fn auto_import(&self, lcu: &Lcu, imported: &mut Option<BuildKey>) {
        let (key, page, title) = {
            let s = self.lock();
            let (Some(game), Some(dd)) = (&s.game, &s.dd) else { return };
            let ready = game.stage == Stage::Select && game.locked_in && matches!(game.mode, Mode::Rift | Mode::Aram);
            if !ready || !s.settings.auto_import || !s.settings.runes || s.manual_import {
                return;
            }
            let fallback = (game.mode == Mode::Aram).then_some(Role::Mid);
            let Some((champ, role)) = game.me().and_then(|p| Some((p.champ, p.role.or(fallback)?))) else { return };
            let versus = game.lane_opponent(s.opponent_pick).map(|p| p.champ);
            let Some((key, page)) = s.best_page(game.mode, champ, role, versus) else { return };
            if *imported == Some(key) {
                return;
            }
            (key, page, page_title(dd, key))
        };
        *imported = Some(key);
        self.import_now(lcu, &page, &title);
    }

    fn sync_stats(&self, lcu: &Lcu, db: &mut Db, puuid: &str) {
        let matches = lcu.matches().unwrap_or_default();
        let ranks = lcu.ranks().unwrap_or_default();
        match db.save(puuid, &matches, &ranks) {
            Ok(()) => self.publish_stats(db, puuid),
            Err(e) => self.notify(format!("Stats were not saved: {e:#}"), false),
        }
    }

    fn publish_stats(&self, db: &Db, puuid: &str) {
        let (matches, ranks) = (db.matches(puuid).unwrap_or_default(), db.ranks(puuid).unwrap_or_default());
        let mut s = self.lock();
        s.matches = Arc::new(matches);
        s.ranks = Arc::new(ranks);
        s.my_puuid = puuid.to_owned();
    }

    /// Reads saved matches from disk and downloads the ones that are missing.
    fn refresh_details(self: &Arc<Self>, lcu: Option<Lcu>) {
        if self.loading_details.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let (mut ids, loaded, wanted, lcu) = {
                let s = me.lock();
                let rows = s.matches.iter().rev().filter(|m| m.duration >= 300);
                let ids: Vec<i64> = rows.map(|m| m.id).collect();
                let loaded: Vec<i64> = s.details.iter().map(|d| d.id).collect();
                let wanted: Vec<i64> =
                    s.matches.iter().filter(|m| s.settings.other_modes || on_rift(m.queue)).map(|m| m.id).collect();
                (ids, loaded, wanted, lcu.filter(|_| s.settings.save_details))
            };
            let keep = me.lock().settings.keep_matches;
            if keep > 0 && ids.len() > keep {
                let old = ids.split_off(keep);
                old.iter().for_each(|id| store::delete_match(*id));
                if old.iter().any(|id| loaded.contains(id)) {
                    let mut left = me.lock().details.to_vec();
                    left.retain(|d| !old.contains(&d.id));
                    me.set_details(left);
                }
            }
            let mut fresh: Vec<Detail> = ids
                .iter()
                .filter(|id| !loaded.contains(id))
                .filter_map(|id| store::load_match(*id))
                .filter_map(|(game, timeline)| Detail::parse(&game, &timeline).ok())
                .collect();
            me.add_details(&mut fresh);
            if let Some(lcu) = lcu {
                let missing: Vec<i64> = ids.into_iter().filter(|id| wanted.contains(id) && !store::has_match(*id)).collect();
                for (i, id) in missing.iter().enumerate() {
                    me.lock().downloads_left = missing.len() - i;
                    if let Ok((game, timeline)) = lcu.match_detail(*id)
                        && let Ok(detail) = Detail::parse(&game, &timeline)
                    {
                        if let Err(e) = store::save_match(*id, &game, &timeline) {
                            me.notify(format!("Match was not saved: {e:#}"), false);
                        }
                        fresh.push(detail);
                    }
                    if fresh.len() >= 5 {
                        me.add_details(&mut fresh);
                    }
                    // Keeps the client responsive while a long history downloads.
                    std::thread::sleep(Duration::from_millis(150));
                }
                me.lock().downloads_left = 0;
                me.add_details(&mut fresh);
            }
            me.loading_details.store(false, Ordering::SeqCst);
        });
    }

    fn add_details(&self, fresh: &mut Vec<Detail>) {
        if fresh.is_empty() {
            return;
        }
        let mut all = self.lock().details.to_vec();
        all.append(fresh);
        all.sort_by_key(|d| d.ts);
        self.set_details(all);
    }

    fn set_details(&self, all: Vec<Detail>) {
        let baseline = Baseline::from_matches(&all);
        let mut s = self.lock();
        s.details = Arc::new(all);
        s.baseline = Arc::new(baseline);
        drop(s);
        self.ctx.request_repaint();
    }

}
fn days_long(days: u64) -> Duration {
    Duration::from_secs(days.max(1) * 24 * 3600)
}

/// Where a champion is played most, for modes without lanes.
pub fn main_role(meta: &Meta, champ: u32) -> Option<Role> {
    let rate = |r: &Role| meta.get(r).and_then(|l| l.iter().find(|e| e.champ == champ)).map(|e| e.role_rate);
    Role::ALL.into_iter().filter_map(|r| Some((r, rate(&r)?))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|r| r.0)
}

pub fn page_title(dd: &DDragon, key: BuildKey) -> String {
    match key.versus {
        _ if key.mode == Mode::Aram => format!("{} ARAM", dd.champ_name(key.champ)),
        Some(v) => format!("{} vs {}", dd.champ_name(key.champ), dd.champ_name(v)),
        None => format!("{} {}", dd.champ_name(key.champ), key.role.label()),
    }
}

/// Fills in missing roles with the lane split that best fits how often each champion plays each role.
fn assign_roles(players: &mut [Player], meta: &Meta) {
    if meta.is_empty() {
        return;
    }
    for ally in [true, false] {
        let team: Vec<usize> = (0..players.len()).filter(|i| players[*i].ally == ally).collect();
        let taken: Vec<Role> = team.iter().filter_map(|i| players[*i].role).collect();
        let free: Vec<Role> = Role::ALL.into_iter().filter(|r| !taken.contains(r)).collect();
        let open: Vec<usize> =
            team.into_iter().filter(|i| players[*i].role.is_none() && players[*i].champ != 0).collect();
        let champs: Vec<u32> = open.iter().map(|i| players[*i].champ).collect();
        let rate = |champ: u32, role: Role| {
            meta.get(&role).and_then(|l| l.iter().find(|e| e.champ == champ)).map_or(0.0, |e| e.role_rate)
        };
        let (_, best) = best_split(&champs, &free, &rate);
        for (i, role) in open.into_iter().zip(best) {
            players[i].role = Some(role);
        }
    }
}

fn best_split(champs: &[u32], free: &[Role], rate: &impl Fn(u32, Role) -> f32) -> (f32, Vec<Role>) {
    let Some((first, rest)) = champs.split_first() else { return (0.0, Vec::new()) };
    let mut best = (f32::MIN, Vec::new());
    for role in free {
        let left: Vec<Role> = free.iter().copied().filter(|r| r != role).collect();
        let (score, mut roles) = best_split(rest, &left, rate);
        let score = score + (rate(*first, *role) + 0.001).ln();
        if score > best.0 {
            roles.insert(0, *role);
            best = (score, roles);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(entries: &[(Role, u32, f32)]) -> Meta {
        let mut m = Meta::new();
        for (role, champ, role_rate) in entries {
            m.entry(*role).or_default().push(MetaEntry { champ: *champ, role_rate: *role_rate, ..Default::default() });
        }
        m
    }

    #[test]
    fn flex_pick_yields_to_the_specialist() {
        let m = meta(&[(Role::Mid, 1, 0.6), (Role::Top, 1, 0.4), (Role::Mid, 2, 0.98), (Role::Top, 2, 0.01)]);
        let mut team = vec![Player { champ: 1, ..Default::default() }, Player { champ: 2, ..Default::default() }];
        assign_roles(&mut team, &m);
        assert_eq!((team[0].role, team[1].role), (Some(Role::Top), Some(Role::Mid)));
    }

    #[test]
    fn known_roles_and_empty_picks_are_left_alone() {
        let mut team =
            vec![Player { champ: 1, role: Some(Role::Support), ..Default::default() }, Player::default()];
        assign_roles(&mut team, &meta(&[(Role::Mid, 1, 1.0)]));
        assert_eq!((team[0].role, team[1].role), (Some(Role::Support), None));
    }

    #[test]
    fn thin_matchup_samples_fall_back_to_overall_runes() {
        let page = |play| RunePage { sample: Sample { play, win: play / 2, pick: 0.5 }, ..Default::default() };
        let mut s = Shared::default();
        let overall = BuildKey { mode: Mode::Rift, champ: 1, role: Role::Mid, versus: None };
        let lane = BuildKey { versus: Some(2), ..overall };
        s.builds.insert(overall, Load::Ready(Arc::new(Build { runes: vec![page(9000)], ..Default::default() })));
        s.builds.insert(lane, Load::Ready(Arc::new(Build { runes: vec![page(40)], ..Default::default() })));
        assert_eq!(s.best_page(Mode::Rift, 1, Role::Mid, Some(2)).unwrap().0, overall);
        s.builds.insert(lane, Load::Ready(Arc::new(Build { runes: vec![page(400)], ..Default::default() })));
        assert_eq!(s.best_page(Mode::Rift, 1, Role::Mid, Some(2)).unwrap().0, lane);
        assert!(s.best_page(Mode::Aram, 1, Role::Mid, None).is_none(), "ARAM never borrows lane runes");
    }
}
