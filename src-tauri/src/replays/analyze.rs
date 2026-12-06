//! Full analysis of one replay: decode the network stream, extract the
//! timeline, compute the stats, cache them.

use std::path::Path;

use crate::base::error::{AppError, AppResult};
use crate::replays::stats::{self, ReplayStats};
use crate::replays::{cache, header, timeline};

/// Stats from the raw file bytes (no cache).
pub fn stats_from_bytes(data: &[u8]) -> Result<ReplayStats, String> {
    let replay = boxcars::ParserBuilder::new(data)
        .on_error_check_crc()
        .must_parse_network_data()
        .parse()
        .map_err(|e| e.to_string())?;
    let summary = header::summarize(&replay, "");
    let tl = timeline::extract(&replay).ok_or_else(|| "no network data".to_owned())?;
    Ok(stats::compute(&tl, &summary.players))
}

/// Cached stats of a replay file, computed on a miss.
pub fn stats_for(path: &Path) -> AppResult<ReplayStats> {
    let data = std::fs::read(path).map_err(|e| AppError::from_game_io(e, path))?;
    let crc = cache::content_crc(&data)
        .ok_or_else(|| AppError::Unsupported(format!("not a replay: {}", path.display())))?;
    if let Some(hit) = cache::get(path, crc) {
        return Ok(hit);
    }
    let started = std::time::Instant::now();
    let stats = stats_from_bytes(&data).map_err(|e| {
        AppError::Unsupported(format!("replay network data could not be decoded: {e}"))
    })?;
    tracing::debug!(?path, ms = started.elapsed().as_millis(), "replay analysed");
    if let Err(err) = cache::put(path, crc, &stats) {
        tracing::warn!(%err, "replay stats not cached");
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every local replay: header + network decode, stats computed, counters
    /// cross-checked. `cargo test -- --ignored local_replays --nocapture`.
    #[test]
    #[ignore = "needs the user's replays (Documents\\My Games\\Rocket League)"]
    fn local_replays() {
        let dirs = crate::replays::listing::demos_dirs();
        let mut files: Vec<_> = dirs
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flat_map(|e| e.flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "replay"))
            .collect();
        files.sort();
        assert!(!files.is_empty(), "no local replays");
        let (mut full, mut header_only, mut failed) = (0, 0, 0);
        for f in &files {
            let data = std::fs::read(f).unwrap();
            let name = f.file_name().unwrap().to_string_lossy();
            let summary = crate::replays::listing::summarize_bytes(&data, "x");
            match (&summary, stats_from_bytes(&data)) {
                (Ok(sum), Ok(st)) => {
                    full += 1;
                    let pads: u32 = st
                        .players
                        .iter()
                        .map(|p| p.boost.big_pads + p.boost.small_pads)
                        .sum();
                    let poss: f32 = st.teams.iter().map(|t| t.possession_seconds).sum();
                    println!(
                        "OK   {name} {:?} pl={:?} players={} active={:.0}s poss={:.0}s pads={} demos={}",
                        sum.name, st.playlist_id, st.players.len(), st.active_seconds, poss, pads, st.demos.len()
                    );
                    for p in &st.players {
                        println!(
                            "       {:<18} t{} touches={:>3} poss={:>5.1}s boost avg={:>4.1}% coll={:>6.1} big={:>2} small={:>2} waste={:>5.1} 0%={:>5.1}s 100%={:>5.1}s speed={:>4.0} ss={:>5.1}s gnd={:>5.1} air={:>5.1} wall={:>5.1} def/mid/off={:.0}/{:.0}/{:.0} behind={:.0} dist={:.0} demos={}/{}",
                            p.name, p.team, p.touches, p.possession_seconds, p.boost.average, p.boost.collected,
                            p.boost.big_pads, p.boost.small_pads, p.boost.wasted, p.boost.seconds_empty, p.boost.seconds_full,
                            p.movement.average_speed, p.movement.supersonic_seconds, p.movement.ground_seconds,
                            p.movement.air_seconds, p.movement.wall_seconds, p.positioning.defensive_third_seconds,
                            p.positioning.neutral_third_seconds, p.positioning.offensive_third_seconds,
                            p.positioning.behind_ball_seconds, p.positioning.average_ball_distance,
                            p.demos_inflicted, p.demos_taken
                        );
                    }
                    assert!(st.active_seconds > 0.0, "{name}: no live play");
                    assert!(
                        poss <= st.active_seconds + 0.5,
                        "{name}: possession > play time"
                    );
                }
                (Ok(_), Err(e)) => {
                    header_only += 1;
                    println!("HDR  {name}: network {e}");
                }
                (Err(e), _) => {
                    failed += 1;
                    println!("FAIL {name}: {e}");
                }
            }
        }
        println!(
            "{} replays: {full} full, {header_only} header only, {failed} failed",
            files.len()
        );
        assert_eq!(failed, 0);
    }

    /// Our detections against the game's own counters (recent builds only):
    /// touches, pad pickups, demolitions.
    #[test]
    #[ignore = "needs the user's replays (Documents\\My Games\\Rocket League)"]
    fn local_replays_vs_game_counters() {
        let (mut touches, mut pads, mut demos) = ([0i64; 2], [0i64; 2], [0i64; 2]);
        for f in crate::replays::listing::demos_dirs()
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flat_map(|e| e.flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "replay"))
        {
            let data = std::fs::read(&f).unwrap();
            let replay = boxcars::ParserBuilder::new(&data)
                .must_parse_network_data()
                .parse()
                .unwrap();
            let tl = timeline::extract(&replay).unwrap();
            let detected = stats::detect_touches(&tl);
            for (i, p) in tl.players.iter().enumerate() {
                let c = p.counters;
                if let Some(t) = c.touches {
                    touches[0] += i64::from(t);
                    touches[1] += detected.iter().filter(|x| x.player == i).count() as i64;
                }
                if let Some(b) = c.boost_pickups {
                    pads[0] += i64::from(b);
                    pads[1] += tl.pickups.iter().filter(|x| x.player == i).count() as i64;
                }
                if let Some(d) = c.demolishes {
                    demos[0] += i64::from(d);
                    demos[1] += tl.demos.iter().filter(|x| x.attacker == Some(i)).count() as i64;
                }
            }
        }
        println!(
            "game vs detected — touches {touches:?}, pad pickups {pads:?}, demolitions {demos:?}"
        );
        let ratio = |x: [i64; 2]| x[1] as f64 / x[0].max(1) as f64;
        assert!((0.8..1.2).contains(&ratio(pads)), "pickups off: {pads:?}");
        assert!((0.8..1.2).contains(&ratio(demos)), "demos off: {demos:?}");
        assert!(
            (0.6..1.4).contains(&ratio(touches)),
            "touches off: {touches:?}"
        );
    }

    /// Renames a copy of each local replay in a temp dir and re-parses it
    /// with every CRC checked (and the network stream decoded).
    #[test]
    #[ignore = "needs the user's replays (Documents\\My Games\\Rocket League)"]
    fn local_replays_rename_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let dirs = crate::replays::listing::demos_dirs();
        let mut n = 0;
        for f in dirs
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flat_map(|e| e.flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "replay"))
        {
            let copy = tmp.path().join(f.file_name().unwrap());
            std::fs::copy(&f, &copy).unwrap();
            let data = std::fs::read(&copy).unwrap();
            let original = boxcars::ParserBuilder::new(&data)
                .always_check_crc()
                .never_parse_network_data()
                .parse()
                .unwrap();
            let before = original
                .properties
                .iter()
                .find(|(k, _)| k == "ReplayName")
                .and_then(|(_, v)| v.as_string())
                .map(str::to_owned);
            // Same name back = byte-identical file (our encoding matches the game's).
            if let Some(b) = before.as_deref().filter(|b| b.is_ascii() && b.trim() == *b) {
                assert_eq!(
                    crate::replays::rename::rename_bytes(&data, b).unwrap(),
                    data,
                    "{f:?}"
                );
            }
            let out = crate::replays::rename::rename_bytes(&data, "ALXS test — renommé").unwrap();
            crate::base::fsx::write_atomic(&copy, &out).unwrap();
            let back = std::fs::read(&copy).unwrap();
            crate::replays::rename::verify(&back, "ALXS test — renommé").unwrap();
            let full = boxcars::ParserBuilder::new(&back)
                .always_check_crc()
                .must_parse_network_data()
                .parse()
                .unwrap();
            assert_eq!(full.network_frames.unwrap().frames.len(), {
                boxcars::ParserBuilder::new(&data)
                    .must_parse_network_data()
                    .parse()
                    .unwrap()
                    .network_frames
                    .unwrap()
                    .frames
                    .len()
            });
            n += 1;
        }
        println!("{n} replays renamed and verified");
        assert!(n > 0);
    }
}
