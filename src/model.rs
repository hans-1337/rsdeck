use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Role {
    Top,
    Jungle,
    Mid,
    Adc,
    Support,
}

impl Role {
    pub const ALL: [Role; 5] = [Role::Top, Role::Jungle, Role::Mid, Role::Adc, Role::Support];

    pub fn opgg(self) -> &'static str {
        match self {
            Role::Top => "top",
            Role::Jungle => "jungle",
            Role::Mid => "mid",
            Role::Adc => "adc",
            Role::Support => "support",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Top => "Top",
            Role::Jungle => "Jungle",
            Role::Mid => "Mid",
            Role::Adc => "Bot",
            Role::Support => "Support",
        }
    }

    pub fn from_riot(s: &str) -> Option<Role> {
        match s.to_ascii_lowercase().as_str() {
            "top" => Some(Role::Top),
            "jungle" => Some(Role::Jungle),
            "middle" | "mid" => Some(Role::Mid),
            "bottom" | "adc" => Some(Role::Adc),
            "utility" | "support" => Some(Role::Support),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub play: u32,
    pub win: u32,
    pub pick: f32,
}

impl Sample {
    pub fn win_rate(&self) -> f32 {
        if self.play == 0 { 0.0 } else { self.win as f32 / self.play as f32 }
    }

    /// Wilson lower bound, so a 3-0 page never outranks one with thousands of games.
    pub fn score(&self) -> f32 {
        if self.play == 0 {
            return 0.0;
        }
        let (n, p, z) = (self.play as f32, self.win_rate(), 1.96_f32);
        let z2 = z * z;
        (p + z2 / (2.0 * n) - z * ((p * (1.0 - p) + z2 / (4.0 * n)) / n).sqrt()) / (1.0 + z2 / n)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ItemSet {
    pub ids: Vec<u32>,
    pub sample: Sample,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RunePage {
    pub primary_style: u32,
    pub primary: Vec<u32>,
    pub sub_style: u32,
    pub sub: Vec<u32>,
    pub shards: Vec<u32>,
    pub sample: Sample,
}

impl RunePage {
    pub fn perk_ids(&self) -> Vec<u32> {
        self.primary.iter().chain(&self.sub).chain(&self.shards).copied().collect()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Counter {
    pub champ: u32,
    pub play: u32,
    pub win_rate: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Build {
    pub win_rate: f32,
    pub play: u32,
    /// OP.GG's tier, 1 is the strongest. 0 means unknown.
    pub tier: u32,
    /// Place among all champions, 1 is the best. 0 means unknown.
    pub rank: u32,
    pub spells: Vec<ItemSet>,
    pub starters: Vec<ItemSet>,
    pub boots: Vec<ItemSet>,
    pub cores: Vec<ItemSet>,
    pub fourth: Vec<ItemSet>,
    pub fifth: Vec<ItemSet>,
    pub sixth: Vec<ItemSet>,
    pub runes: Vec<RunePage>,
    pub skill_order: Vec<String>,
    pub skill_max: Vec<String>,
    pub counters: Vec<Counter>,
    pub tip: Option<String>,
    pub play_style: Option<String>,
    pub lane_winner: Option<String>,
    pub solo_kill_winner: Option<String>,
}

impl Build {
    /// Boots plus core plus the most popular follow-ups, capped at six slots.
    pub fn full_path(&self) -> Vec<u32> {
        let mut path: Vec<u32> = Vec::new();
        if let Some(core) = self.cores.first() {
            path.extend(&core.ids);
        }
        if let Some(boots) = self.boots.first().and_then(|b| b.ids.first())
            && !path.contains(boots)
        {
            path.insert(path.len().min(1), *boots);
        }
        for options in [&self.fourth, &self.fifth, &self.sixth] {
            if path.len() >= 6 {
                break;
            }
            if let Some(id) = options.iter().flat_map(|s| &s.ids).find(|id| !path.contains(id)) {
                path.push(*id);
            }
        }
        path
    }

    pub fn against(&self, champ: u32) -> Option<&Counter> {
        self.counters.iter().find(|c| c.champ == champ)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Augment {
    pub id: u32,
    pub name: String,
    /// In-game rarity: 3 silver, 4 gold, 5 prismatic.
    pub rarity: u32,
    pub performance: f32,
    pub popular: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Mode {
    #[default]
    Rift,
    Aram,
    Arena,
    Other,
}

impl Mode {
    pub fn of(map: u64, name: &str) -> Self {
        match (map, name) {
            (30, _) | (_, "CHERRY") => Mode::Arena,
            (12, _) | (_, "ARAM" | "KIWI") => Mode::Aram,
            (11, _) => Mode::Rift,
            _ => Mode::Other,
        }
    }

    pub fn of_queue(queue: i64) -> Self {
        match queue {
            450 | 720 | 2400 => Mode::Aram,
            1700..=1799 => Mode::Arena,
            q if on_rift(q) => Mode::Rift,
            _ => Mode::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Rift => "Normal",
            Mode::Aram => "ARAM",
            Mode::Arena => "Arena",
            Mode::Other => "Special mode",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct BuildKey {
    pub mode: Mode,
    pub champ: u32,
    pub role: Role,
    pub versus: Option<u32>,
}

impl BuildKey {
    /// ARAM has no lanes, but OP.GG still wants a position in the request.
    pub fn aram(champ: u32) -> Self {
        BuildKey { mode: Mode::Aram, champ, role: Role::Mid, versus: None }
    }
}

#[derive(Clone, Debug)]
pub enum Load<T> {
    Pending,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Select,
    Live,
}

#[derive(Clone, Debug, Default)]
pub struct Player {
    pub name: String,
    pub tag: String,
    pub champ: u32,
    pub role: Option<Role>,
    pub ally: bool,
    pub me: bool,
    pub level: u32,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub cs: u32,
    pub items: Vec<u32>,
    pub dead: bool,
}

impl Player {
    pub fn riot_id(&self) -> Option<String> {
        (!self.name.is_empty() && !self.tag.is_empty()).then(|| format!("{}#{}", self.name, self.tag))
    }
}

#[derive(Clone, Debug)]
pub struct Game {
    pub stage: Stage,
    pub players: Vec<Player>,
    pub time: f32,
    pub gold: f32,
    pub locked_in: bool,
    pub mode: Mode,
    /// Champions you could still switch to: ARAM cards and the bench.
    pub pool: Vec<u32>,
}

impl Game {
    pub fn me(&self) -> Option<&Player> {
        self.players.iter().find(|p| p.me)
    }

    pub fn lane_opponent(&self, picked: Option<u32>) -> Option<&Player> {
        let enemies = || self.players.iter().filter(|p| !p.ally && p.champ != 0);
        if let Some(chosen) = picked.and_then(|c| enemies().find(|p| p.champ == c)) {
            return Some(chosen);
        }
        let role = self.me()?.role?;
        enemies().find(|p| p.role == Some(role))
    }
}

#[derive(Clone, Debug, Default)]
pub struct ChampStat {
    pub champ: u32,
    pub play: u32,
    pub win: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Profile {
    pub tier: Option<String>,
    pub division: String,
    pub lp: i32,
    /// The client reports zero losses for everyone but you, so a win rate can't be worked out.
    pub wins: u32,
    pub champs: Vec<ChampStat>,
    pub games: Vec<crate::insight::Perf>,
    /// Champion counts cover the whole season instead of recent games.
    pub season: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MetaEntry {
    pub champ: u32,
    pub role_rate: f32,
    pub win_rate: f32,
    pub play: u32,
    pub tier: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatchRow {
    pub id: i64,
    pub ts: i64,
    pub duration: i64,
    pub queue: i64,
    pub champ: u32,
    pub win: bool,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub cs: u32,
    pub gold: u32,
    pub damage: u32,
    pub vision: u32,
    pub items: Vec<u32>,
}

impl MatchRow {
    pub fn minutes(&self) -> f32 {
        (self.duration as f32 / 60.0).max(1.0)
    }

    pub fn kda(&self) -> f32 {
        (self.kills + self.assists) as f32 / self.deaths.max(1) as f32
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RankSnapshot {
    pub ts: i64,
    pub queue: String,
    pub tier: String,
    pub division: String,
    pub lp: i32,
    pub wins: u32,
    pub losses: u32,
}

const TIERS: [&str; 7] = ["IRON", "BRONZE", "SILVER", "GOLD", "PLATINUM", "EMERALD", "DIAMOND"];

impl RankSnapshot {
    /// One continuous ladder: 400 LP per tier, Master and above stacked on top of Diamond.
    pub fn ladder(&self) -> f32 {
        match TIERS.iter().position(|t| *t == self.tier) {
            Some(i) => {
                let div = match self.division.as_str() {
                    "I" => 3,
                    "II" => 2,
                    "III" => 1,
                    _ => 0,
                };
                (i * 400 + div * 100) as f32 + self.lp as f32
            }
            None => 2800.0 + self.lp as f32,
        }
    }

    pub fn label(&self) -> String {
        if TIERS.contains(&self.tier.as_str()) {
            format!("{} {} · {} LP", title_case(&self.tier), self.division, self.lp)
        } else {
            format!("{} · {} LP", title_case(&self.tier), self.lp)
        }
    }
}

pub fn on_rift(queue: i64) -> bool {
    [400, 420, 430, 440, 480, 490, 700].contains(&queue)
}

pub fn ladder_label(v: f32) -> String {
    if v >= 2800.0 {
        return format!("Master {} LP", (v - 2800.0) as i32);
    }
    let v = v.max(0.0) as usize;
    let div = ["IV", "III", "II", "I"][(v % 400) / 100];
    format!("{} {} {} LP", title_case(TIERS[v / 400]), div, v % 100)
}

pub fn title_case(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
        None => String::new(),
    }
}

/// Where rank and recent games of the other players come from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Source {
    #[default]
    Client,
    Opgg,
    Off,
}

/// Version 0.1 stored a plain on/off flag here.
fn source_or_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Source, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Flag(bool),
        Source(Source),
    }
    Ok(match Stored::deserialize(d)? {
        Stored::Flag(true) => Source::Client,
        Stored::Flag(false) => Source::Off,
        Stored::Source(s) => s,
    })
}

/// How hard the app works to stay smooth, traded against CPU and battery.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Performance {
    Smooth,
    #[default]
    Balanced,
    Saver,
}

impl Performance {
    /// Milliseconds between live-game reads: in a game, and idle.
    pub fn poll(self) -> (u64, u64) {
        match self {
            Performance::Smooth => (1000, 2000),
            Performance::Balanced => (2000, 5000),
            Performance::Saver => (5000, 12000),
        }
    }

    pub fn backdrop(self) -> bool {
        self != Performance::Saver
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Panel {
    Tips,
    Enemies,
    Allies,
    Build,
    Skills,
    Runes,
    Lane,
    Matchups,
    Picks,
    Record,
}

impl Panel {
    pub fn offered(mode: Mode) -> &'static [Panel] {
        use Panel::*;
        match mode {
            Mode::Rift | Mode::Other => &[Tips, Enemies, Allies, Build, Skills, Runes, Lane, Matchups],
            Mode::Aram => &[Picks, Tips, Enemies, Allies, Build, Skills, Runes, Record],
            Mode::Arena => &[Picks, Enemies, Build, Skills, Record],
        }
    }

    pub fn about(self, mode: Mode) -> &'static str {
        match self {
            Panel::Tips => "What changed in the game and your options",
            Panel::Enemies if mode == Mode::Arena => "Everyone in the lobby with their score",
            Panel::Enemies | Panel::Allies if mode == Mode::Aram => "Champion tiers, ranks and scores",
            Panel::Enemies | Panel::Allies => "Ranks, strong and weak sides, scores",
            Panel::Build if mode == Mode::Arena => "Items from Summoner's Rift as a starting point",
            Panel::Build => "Items in order, with what you already own",
            Panel::Skills => "Which ability to level and when",
            Panel::Runes => "Best rune pages with one-click import",
            Panel::Lane => "How the matchup is usually played",
            Panel::Matchups => "Your champion's hardest and easiest lanes",
            Panel::Picks if mode == Mode::Arena => "Your best champions, during champion select",
            Panel::Picks => "Champions you can take, ranked by ARAM tier",
            Panel::Record => "Your own results with this champion and mode",
        }
    }

    pub fn label(self, mode: Mode) -> &'static str {
        match self {
            Panel::Picks => "Best picks",
            Panel::Record => "Your record",
            Panel::Enemies if mode == Mode::Arena => "Players",
            Panel::Tips => "Tips",
            Panel::Enemies => "Enemy team",
            Panel::Allies => "Your team",
            Panel::Build => "Build",
            Panel::Skills => "Skill order",
            Panel::Runes => "Runes",
            Panel::Lane => "Lane advice",
            Panel::Matchups => "Lane matchups",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shift {
    Left,
    Right,
    Up,
    Down,
    Hide,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveLayout(pub [Vec<Panel>; 3]);

impl Default for LiveLayout {
    fn default() -> Self {
        // The drawn layout: your team and tips on the left, build in the middle, enemies and lane on the right.
        Self([
            vec![Panel::Allies, Panel::Tips],
            vec![Panel::Build, Panel::Skills, Panel::Runes],
            vec![Panel::Enemies, Panel::Lane, Panel::Matchups],
        ])
    }
}

impl LiveLayout {
    pub fn standard(mode: Mode) -> Self {
        use Panel::*;
        match mode {
            Mode::Rift | Mode::Other => Self::default(),
            Mode::Aram => Self([vec![Enemies, Allies], vec![Picks, Tips, Build], vec![Runes, Skills, Record]]),
            Mode::Arena => Self([vec![Enemies], vec![Picks, Build], vec![Skills, Record]]),
        }
    }

    pub fn hidden(&self, mode: Mode) -> Vec<Panel> {
        Panel::offered(mode).iter().copied().filter(|p| !self.0.iter().flatten().any(|q| q == p)).collect()
    }

    pub fn show(&mut self, panel: Panel) {
        if let Some(column) = self.0.iter_mut().min_by_key(|c| c.len()) {
            column.push(panel);
        }
    }

    pub fn shift(&mut self, panel: Panel, shift: Shift) {
        let Some((col, row)) =
            self.0.iter().enumerate().find_map(|(c, v)| Some((c, v.iter().position(|p| *p == panel)?)))
        else {
            return;
        };
        match shift {
            Shift::Up if row > 0 => self.0[col].swap(row, row - 1),
            Shift::Down if row + 1 < self.0[col].len() => self.0[col].swap(row, row + 1),
            Shift::Left | Shift::Right => {
                let to = if shift == Shift::Left { col.checked_sub(1) } else { Some(col + 1).filter(|c| *c < 3) };
                if let Some(to) = to {
                    self.0[col].remove(row);
                    let at = row.min(self.0[to].len());
                    self.0[to].insert(at, panel);
                }
            }
            Shift::Hide => {
                self.0[col].remove(row);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub live: LiveLayout,
    pub live_aram: LiveLayout,
    pub live_arena: LiveLayout,
    /// Champion artwork behind the pages.
    pub backdrop: bool,
    pub auto_import: bool,
    pub matchup_runes: bool,
    #[serde(alias = "player_lookup", deserialize_with = "source_or_flag")]
    pub players: Source,
    pub builds: bool,
    pub runes: bool,
    pub matchups: bool,
    pub second_monitor: bool,
    pub save_details: bool,
    pub other_modes: bool,
    /// How many of the newest matches keep their full details. 0 keeps all.
    pub keep_matches: usize,
    /// 0 means no limit.
    pub image_mb: u64,
    pub build_days: u64,
    /// Extra zoom on top of the automatic fit to the window.
    pub dpi: f32,
    pub performance: Performance,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            live: LiveLayout::default(),
            live_aram: LiveLayout::standard(Mode::Aram),
            live_arena: LiveLayout::standard(Mode::Arena),
            backdrop: true,
            auto_import: true,
            matchup_runes: true,
            players: Source::Client,
            builds: true,
            runes: true,
            matchups: true,
            second_monitor: true,
            save_details: true,
            other_modes: true,
            keep_matches: 0,
            image_mb: 0,
            build_days: 3,
            dpi: 1.0,
            performance: Performance::Balanced,
        }
    }
}

impl Settings {
    pub fn layout(&mut self, mode: Mode) -> &mut LiveLayout {
        match mode {
            Mode::Aram => &mut self.live_aram,
            Mode::Arena => &mut self.live_arena,
            Mode::Rift | Mode::Other => &mut self.live,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wilson_prefers_large_samples() {
        let tiny = Sample { play: 3, win: 3, pick: 0.0 };
        let big = Sample { play: 5000, win: 2650, pick: 0.0 };
        assert!(big.score() > tiny.score());
    }

    #[test]
    fn panels_move_without_getting_lost() {
        let mut l = LiveLayout::default();
        l.shift(Panel::Allies, Shift::Left);
        l.shift(Panel::Allies, Shift::Up);
        l.shift(Panel::Matchups, Shift::Right);
        assert_eq!(l, LiveLayout::default(), "moves past an edge do nothing");
        l.shift(Panel::Build, Shift::Left);
        assert_eq!(l.0[0], [Panel::Build, Panel::Allies, Panel::Tips]);
        l.shift(Panel::Build, Shift::Hide);
        assert_eq!(l.hidden(Mode::Rift), [Panel::Build]);
        l.show(Panel::Build);
        assert!(l.hidden(Mode::Rift).is_empty());
    }

    #[test]
    fn every_mode_starts_with_all_its_panels() {
        for mode in [Mode::Rift, Mode::Aram, Mode::Arena] {
            let l = LiveLayout::standard(mode);
            assert!(l.hidden(mode).is_empty());
            assert!(l.0.iter().flatten().all(|p| Panel::offered(mode).contains(p)));
        }
        assert_eq!((Mode::of(12, "ARAM"), Mode::of(30, "CHERRY"), Mode::of(11, "CLASSIC")), (Mode::Aram, Mode::Arena, Mode::Rift));
    }

    #[test]
    fn old_settings_files_still_load() {
        let s: Settings = serde_json::from_str(r#"{"accent":"Valorant","auto_import":false,"player_lookup":false}"#).unwrap();
        assert!(!s.auto_import && s.live == LiveLayout::default());
        assert_eq!(s.players, Source::Off, "the old player-lookup flag must map to Off");
        let again: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(again.players, Source::Off);
    }

    #[test]
    fn ladder_is_continuous() {
        let snap = |tier: &str, division: &str, lp| RankSnapshot {
            tier: tier.into(),
            division: division.into(),
            lp,
            ..Default::default()
        };
        assert_eq!(snap("GOLD", "I", 100).ladder(), snap("PLATINUM", "IV", 0).ladder());
        assert_eq!(snap("MASTER", "I", 40).ladder(), 2840.0);
        assert_eq!(ladder_label(snap("GOLD", "II", 45).ladder()), "Gold II 45 LP");
    }
}
