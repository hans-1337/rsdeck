use crate::model::*;
use crate::store;
use anyhow::Result;
use rusqlite::{Connection, params};

pub struct Db(Connection);

impl Db {
    pub fn open() -> Result<Self> {
        Self::init(Connection::open(store::league_dir()?.join("stats.db"))?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS matches (
                puuid TEXT NOT NULL, id INTEGER NOT NULL, ts INTEGER NOT NULL, duration INTEGER NOT NULL,
                queue INTEGER NOT NULL, champ INTEGER NOT NULL, win INTEGER NOT NULL,
                kills INTEGER NOT NULL, deaths INTEGER NOT NULL, assists INTEGER NOT NULL,
                cs INTEGER NOT NULL, gold INTEGER NOT NULL, damage INTEGER NOT NULL, vision INTEGER NOT NULL,
                items TEXT NOT NULL, PRIMARY KEY (puuid, id));
             CREATE TABLE IF NOT EXISTS ranks (
                puuid TEXT NOT NULL, ts INTEGER NOT NULL, queue TEXT NOT NULL, tier TEXT NOT NULL,
                division TEXT NOT NULL, lp INTEGER NOT NULL, wins INTEGER NOT NULL, losses INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS last_account (one INTEGER PRIMARY KEY CHECK (one = 1), puuid TEXT NOT NULL);",
        )?;
        Ok(Db(conn))
    }

    pub fn last_account(&self) -> Option<String> {
        self.0.query_row("SELECT puuid FROM last_account", [], |r| r.get(0)).ok()
    }

    pub fn save(&mut self, puuid: &str, matches: &[MatchRow], ranks: &[RankSnapshot]) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute("INSERT OR REPLACE INTO last_account VALUES (1, ?1)", [puuid])?;
        for m in matches {
            tx.execute(
                "INSERT OR REPLACE INTO matches VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                params![
                    puuid, m.id, m.ts, m.duration, m.queue, m.champ, m.win, m.kills, m.deaths, m.assists, m.cs,
                    m.gold, m.damage, m.vision, serde_json::to_string(&m.items)?
                ],
            )?;
        }
        for r in ranks {
            tx.execute(
                "INSERT INTO ranks SELECT ?1,?2,?3,?4,?5,?6,?7,?8 WHERE NOT EXISTS (
                    SELECT 1 FROM (SELECT * FROM ranks WHERE puuid=?1 AND queue=?3 ORDER BY ts DESC LIMIT 1)
                    WHERE tier=?4 AND division=?5 AND lp=?6 AND wins=?7 AND losses=?8)",
                params![puuid, r.ts, r.queue, r.tier, r.division, r.lp, r.wins, r.losses],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn matches(&self, puuid: &str) -> Result<Vec<MatchRow>> {
        let mut q = self.0.prepare(
            "SELECT id,ts,duration,queue,champ,win,kills,deaths,assists,cs,gold,damage,vision,items
             FROM matches WHERE puuid=?1 ORDER BY ts",
        )?;
        let rows = q.query_map([puuid], |r| {
            Ok(MatchRow {
                id: r.get(0)?,
                ts: r.get(1)?,
                duration: r.get(2)?,
                queue: r.get(3)?,
                champ: r.get(4)?,
                win: r.get(5)?,
                kills: r.get(6)?,
                deaths: r.get(7)?,
                assists: r.get(8)?,
                cs: r.get(9)?,
                gold: r.get(10)?,
                damage: r.get(11)?,
                vision: r.get(12)?,
                items: serde_json::from_str(&r.get::<_, String>(13)?).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn ranks(&self, puuid: &str) -> Result<Vec<RankSnapshot>> {
        let mut q =
            self.0.prepare("SELECT ts,queue,tier,division,lp,wins,losses FROM ranks WHERE puuid=?1 ORDER BY ts")?;
        let rows = q.query_map([puuid], |r| {
            Ok(RankSnapshot {
                ts: r.get(0)?,
                queue: r.get(1)?,
                tier: r.get(2)?,
                division: r.get(3)?,
                lp: r.get(4)?,
                wins: r.get(5)?,
                losses: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resyncing_does_not_duplicate() {
        let mut db = Db::init(Connection::open_in_memory().unwrap()).unwrap();
        let m = MatchRow { id: 1, ts: 5, win: true, items: vec![3118], ..Default::default() };
        let mut r = RankSnapshot { ts: 1, queue: "q".into(), tier: "GOLD".into(), lp: 10, ..Default::default() };
        db.save("me", &[m.clone()], &[r.clone()]).unwrap();
        r.ts = 2;
        db.save("me", &[m.clone()], &[r.clone()]).unwrap();
        assert_eq!(db.matches("me").unwrap(), [m]);
        assert_eq!(db.ranks("me").unwrap().len(), 1);
        r.lp = 30;
        db.save("me", &[], &[r]).unwrap();
        assert_eq!(db.ranks("me").unwrap().len(), 2);
        assert!(db.matches("someone else").unwrap().is_empty());
        assert_eq!(db.last_account().as_deref(), Some("me"));
    }
}
