# RSDeck

**A second-monitor companion for League of Legends.** RSDeck reads the data League
already serves on your own machine and lays it out on your second screen as a
clean, glanceable deck — a live in-game overlay, build and rune explorer, and your
personal match history and stats — so you never have to alt-tab mid-game.

Built in Rust with [egui](https://github.com/emilk/egui). Windows only (it reads
the League client and in-game APIs that run locally).

---

## Features

**Live game**
- A customizable panel deck for the champion select and the live match: your team
  and the enemy team, recommended build and skill order, runes, your lane matchup,
  and quick tips.
- Rearrange and resize panels per queue; your layout is remembered.
- Works for Summoner's Rift, ARAM, Arena, and ARAM Mayhem (with augment picks).
- One click imports a recommended rune page straight into the League client — it
  only ever touches rune pages RSDeck created, never your own.

**Explore**
- Look up builds, skill orders, and runes for any champion outside of a game.
- *Normal* lets you tick lane roles as checkboxes, so you can line up off-meta
  picks (a support item set against a top laner, a jungler on bot, and so on).
- *ARAM* and *ARAM Mayhem* views, with augments ranked by how well they perform
  on the champion.

**Stats**
- **Overall** — your rank, mastery, and win-rate / KDA trends as graphs.
- **Matches** — your recent games with per-match detail and key moments.
- **Champions** and **Lanes** — your performance broken down, filterable by queue.

**Comfort**
- Opens maximized on your second monitor automatically.
- Champion artwork backdrop behind the pages (toggleable).
- Adjustable display scale and three performance tiers, so the tracker stays out
  of the game's way.

---

## How it gets its data

RSDeck only reads APIs that run **on your own PC** plus public game data:

- **League Client (LCU)** and the **Live Client Data API** — the local endpoints
  League itself exposes for your current session and live match.
- **Data Dragon** — Riot's public static data (champions, items, icons).
- A public community build-and-meta service for recommended builds, runes, and
  augments. These responses are cached locally so repeated lookups are fast and
  light on the network.

It does not log you in anywhere, does not need your Riot password, and sends no
personal data to any third party.

### Where your data lives

Everything RSDeck stores sits under `Documents/.rsdeck/league` — your settings,
saved layouts, cached match details, and cached build/image data. You can clear
the caches or trim old matches from **Settings → Storage**.

---

## Building & running

You need a recent [Rust toolchain](https://rustup.rs/) (edition 2024).

```powershell
# debug build + run
cargo run

# optimized release build
cargo build --release
# the binary lands at target\release\rsdeck.exe
```

Start League as usual; RSDeck picks up the client and the live game on its own.

---

## License

Released under the [MIT License](LICENSE).

---

## Disclaimer

RSDeck is an independent, unofficial project. It isn't endorsed by, affiliated
with, or sponsored by Riot Games, and it doesn't reflect the views or opinions of
Riot Games or anyone officially involved in producing or managing League of
Legends. League of Legends and Riot Games are trademarks or registered trademarks
of Riot Games, Inc.
