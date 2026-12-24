use crate::store;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use reqwest::blocking::Client;
use serde_json::Value;
use std::collections::HashMap;

const CDN: &str = "https://ddragon.leagueoflegends.com/cdn";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Champion {
    pub key: u32,
    pub id: String,
    pub name: String,
    pub attack: u32,
    pub magic: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    pub gold: u32,
    pub summary: String,
    #[serde(default)]
    pub boots: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rune {
    pub name: String,
    pub icon: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct DDragon {
    pub version: String,
    champs: HashMap<u32, Champion>,
    items: HashMap<u32, Item>,
    runes: HashMap<u32, Rune>,
    spells: HashMap<u32, (String, String)>,
}

impl DDragon {
    /// Downloads only when the patch changed; without a connection the last saved patch is used.
    pub fn load(http: &Client) -> Result<Self> {
        const FILE: &str = "cache/gamedata2.json";
        let saved: Option<Self> = store::load_json(FILE, None);
        let latest = Self::latest_version(http);
        match (saved, latest) {
            (Some(dd), Ok(v)) if dd.version == v => Ok(dd),
            (Some(dd), Err(_)) => Ok(dd),
            (saved, Ok(v)) => match (Self::fetch(http, v), saved) {
                (Ok(dd), _) => {
                    let _ = store::save_json(FILE, &dd);
                    Ok(dd)
                }
                (Err(_), Some(old)) => Ok(old),
                (Err(e), None) => Err(e),
            },
            (None, Err(e)) => Err(e),
        }
    }

    fn latest_version(http: &Client) -> Result<String> {
        let versions: Value =
            http.get("https://ddragon.leagueoflegends.com/api/versions.json").send()?.error_for_status()?.json()?;
        Ok(versions[0].as_str().context("No Data Dragon version")?.to_owned())
    }

    fn fetch(http: &Client, version: String) -> Result<Self> {
        let get = |url: String| -> Result<Value> { Ok(http.get(url).send()?.error_for_status()?.json()?) };
        let data = |file: &str| get(format!("{CDN}/{version}/data/en_US/{file}.json"));

        let mut dd = DDragon::default();
        for c in data("champion")?["data"].as_object().into_iter().flat_map(|m| m.values()) {
            let key = parse_id(&c["key"]);
            let text = |k: &str| c[k].as_str().unwrap_or_default().to_owned();
            let info = |k: &str| c["info"][k].as_u64().unwrap_or(0) as u32;
            dd.champs.insert(key, Champion {
                key,
                id: text("id"),
                name: text("name"),
                attack: info("attack"),
                magic: info("magic"),
            });
        }
        for (id, i) in data("item")?["data"].as_object().into_iter().flatten() {
            dd.items.insert(id.parse().unwrap_or(0), Item {
                name: i["name"].as_str().unwrap_or_default().to_owned(),
                gold: i["gold"]["total"].as_u64().unwrap_or(0) as u32,
                summary: i["plaintext"].as_str().unwrap_or_default().to_owned(),
                boots: i["tags"].as_array().into_iter().flatten().any(|t| t == "Boots"),
            });
        }
        for s in data("summoner")?["data"].as_object().into_iter().flat_map(|m| m.values()) {
            let text = |k: &str| s[k].as_str().unwrap_or_default().to_owned();
            dd.spells.insert(parse_id(&s["key"]), (text("id"), text("name")));
        }
        for tree in data("runesReforged")?.as_array().into_iter().flatten() {
            let slots = tree["slots"].as_array().into_iter().flatten();
            let runes = slots.flat_map(|s| s["runes"].as_array().into_iter().flatten());
            for r in runes.chain(std::iter::once(tree)) {
                dd.runes.insert(r["id"].as_u64().unwrap_or(0) as u32, Rune {
                    name: r["name"].as_str().unwrap_or_default().to_owned(),
                    icon: format!("{CDN}/img/{}", r["icon"].as_str().unwrap_or_default()),
                });
            }
        }
        for (id, name, icon) in [
            (5008, "Adaptive Force", "AdaptiveForce"),
            (5005, "Attack Speed", "AttackSpeed"),
            (5007, "Ability Haste", "CDRScaling"),
            (5001, "Scaling Health", "HealthScaling"),
            (5010, "Move Speed", "MovementSpeed"),
            (5011, "Health", "HealthPlus"),
            (5013, "Tenacity and Slow Resist", "Tenacity"),
        ] {
            dd.runes.insert(id, Rune {
                name: name.into(),
                icon: format!("{CDN}/img/perk-images/StatMods/StatMods{icon}Icon.png"),
            });
        }
        dd.version = version;
        Ok(dd)
    }

    pub fn champ(&self, key: u32) -> Option<&Champion> {
        self.champs.get(&key)
    }

    pub fn champ_name(&self, key: u32) -> &str {
        self.champ(key).map_or("Unknown", |c| &c.name)
    }

    pub fn champ_by_name(&self, name: &str) -> Option<&Champion> {
        self.champs.values().find(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// The live game API reports names such as `game_character_displayname_MonkeyKing`.
    pub fn champ_by_raw(&self, raw: &str) -> Option<&Champion> {
        let id = raw.rsplit('_').next()?;
        self.champs.values().find(|c| c.id.eq_ignore_ascii_case(id))
    }

    pub fn champs_sorted(&self) -> Vec<&Champion> {
        let mut all: Vec<_> = self.champs.values().collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all
    }

    pub fn item(&self, id: u32) -> Option<&Item> {
        self.items.get(&id)
    }

    pub fn is_boots(&self, id: u32) -> bool {
        self.item(id).is_some_and(|i| i.boots)
    }

    pub fn profile_icon(&self, id: u32) -> String {
        format!("{CDN}/{}/img/profileicon/{id}.png", self.version)
    }

    pub fn rune(&self, id: u32) -> Option<&Rune> {
        self.runes.get(&id)
    }

    pub fn spell_name(&self, id: u32) -> &str {
        self.spells.get(&id).map_or("", |s| &s.1)
    }

    pub fn champ_icon(&self, key: u32) -> Option<String> {
        self.champ(key).map(|c| format!("{CDN}/{}/img/champion/{}.png", self.version, c.id))
    }

    pub fn splash(&self, key: u32) -> Option<String> {
        self.champ(key).map(|c| format!("{CDN}/img/champion/splash/{}_0.jpg", c.id))
    }

    pub fn map_image(&self, map: u64) -> String {
        format!("{CDN}/{}/img/map/map{map}.png", self.version)
    }

    pub fn item_icon(&self, id: u32) -> String {
        format!("{CDN}/{}/img/item/{id}.png", self.version)
    }

    pub fn spell_icon(&self, id: u32) -> Option<String> {
        self.spells.get(&id).map(|s| format!("{CDN}/{}/img/spell/{}.png", self.version, s.0))
    }
}

fn parse_id(v: &Value) -> u32 {
    v.as_str().and_then(|s| s.parse().ok()).unwrap_or(0)
}
