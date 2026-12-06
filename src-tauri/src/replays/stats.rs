//! Advanced per-replay stats, computed from a [`Timeline`] by pure
//! functions: possession, boost, movement, positioning, demolitions and a
//! position heatmap. Formulas and constants: `docs_rl/replay_stats.md`.
//!
//! Time-based stats only count live play (`FrameSample::active`): no
//! kickoff countdown, no goal celebration. Boost pickups count whenever
//! they happen.

use serde::{Deserialize, Serialize};

use crate::replays::field::{self, Pad, Surface, Third};
use crate::replays::header::HeaderPlayer;
use crate::replays::timeline::Timeline;

/// Bump on any formula change: cached stats are recomputed.
pub const STATS_VERSION: u32 = 1;

/// A ball velocity change at least this large (uu/s) between two frames is
/// a hit candidate (gravity alone changes it by ~22 uu/s per frame).
const HIT_DELTA_V: f32 = 350.0;
/// ...if a car centre is within this distance of the ball centre (ball
/// radius 93 + half a car + one frame of travel).
const HIT_DISTANCE: f32 = 280.0;
/// Consecutive hits by the same player closer than this are one touch.
const HIT_DEBOUNCE_SECONDS: f32 = 0.25;

/// A ball touch detected from the physics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Touch {
    pub frame: usize,
    pub player: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct BoostStats {
    /// Boost gained from pads, in % of a full tank (100 = one full tank).
    pub collected: f32,
    pub big_pads: u32,
    pub small_pads: u32,
    /// What the pads offered but did not fit in the tank (%).
    pub wasted: f32,
    /// Pads taken with an already full tank.
    pub pickups_at_full: u32,
    pub seconds_empty: f32,
    pub seconds_full: f32,
    /// Time-weighted average (%).
    pub average: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MovementStats {
    /// uu/s.
    pub average_speed: f32,
    pub supersonic_seconds: f32,
    pub ground_seconds: f32,
    pub air_seconds: f32,
    /// Walls, corners and ceiling.
    pub wall_seconds: f32,
    /// uu.
    pub distance: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PositioningStats {
    pub defensive_third_seconds: f32,
    pub neutral_third_seconds: f32,
    pub offensive_third_seconds: f32,
    /// Between the ball and the own goal.
    pub behind_ball_seconds: f32,
    pub ahead_ball_seconds: f32,
    /// uu, time-weighted.
    pub average_ball_distance: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlayerStats {
    pub name: String,
    pub team: u8,
    pub bot: bool,
    pub score: i32,
    pub goals: i32,
    pub assists: i32,
    pub saves: i32,
    pub shots: i32,
    pub touches: u32,
    pub possession_seconds: f32,
    pub demos_inflicted: u32,
    pub demos_taken: u32,
    /// Live-play time with a car on the pitch.
    pub played_seconds: f32,
    pub boost: BoostStats,
    pub movement: MovementStats,
    pub positioning: PositioningStats,
    /// `HEAT_COLS × HEAT_ROWS` cells, row 0 = orange's back wall, scaled so
    /// the player's busiest cell is 1000.
    pub heatmap: Vec<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TeamStats {
    pub team: u8,
    pub goals: i32,
    pub shots: i32,
    pub saves: i32,
    pub assists: i32,
    pub touches: u32,
    pub possession_seconds: f32,
    pub demos_inflicted: u32,
    pub boost_collected: f32,
    pub big_pads: u32,
    pub small_pads: u32,
    pub boost_wasted: f32,
    pub supersonic_seconds: f32,
    pub defensive_third_seconds: f32,
    pub neutral_third_seconds: f32,
    pub offensive_third_seconds: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct DemoEvent {
    /// Seconds from the start of the recording.
    pub time: f32,
    pub attacker: Option<String>,
    pub victim: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReplayStats {
    pub version: u32,
    pub playlist_id: Option<i32>,
    /// Live-play time (ball in play).
    pub active_seconds: f32,
    pub heatmap_cols: u32,
    pub heatmap_rows: u32,
    pub teams: Vec<TeamStats>,
    pub players: Vec<PlayerStats>,
    pub demos: Vec<DemoEvent>,
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn norm(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// Ball touches from the physics: the ball's velocity jumps while a car is
/// next to it (the nearest car gets the touch). Wall and floor bounces have
/// no car close by. Works on every game build (the game's own touch
/// counter only exists in recent ones, and lags the contact).
pub fn detect_touches(tl: &Timeline) -> Vec<Touch> {
    let mut out: Vec<Touch> = Vec::new();
    let mut last: Option<(usize, f32)> = None;
    for fi in 1..tl.frames.len() {
        let (prev, cur) = (&tl.frames[fi - 1], &tl.frames[fi]);
        let (Some(b0), Some(b1)) = (prev.ball, cur.ball) else {
            continue;
        };
        let dv = norm([
            b1.vel[0] - b0.vel[0],
            b1.vel[1] - b0.vel[1],
            b1.vel[2] - b0.vel[2],
        ]);
        if dv < HIT_DELTA_V {
            continue;
        }
        let mut best: Option<(f32, usize)> = None;
        for p in 0..tl.players.len() {
            let d_now = cur
                .cars
                .get(p)
                .copied()
                .flatten()
                .map(|c| dist(c.pos, b1.pos));
            let d_before = prev
                .cars
                .get(p)
                .copied()
                .flatten()
                .map(|c| dist(c.pos, b0.pos));
            let d = match (d_now, d_before) {
                (Some(a), Some(b)) => a.min(b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => continue,
            };
            if d <= HIT_DISTANCE && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, p));
            }
        }
        let Some((_, player)) = best else { continue };
        if let Some((lp, lt)) = last {
            if lp == player && cur.time - lt < HIT_DEBOUNCE_SECONDS {
                continue;
            }
        }
        last = Some((player, cur.time));
        out.push(Touch { frame: fi, player });
    }
    out
}

/// Seconds of possession per player: the last player to touch the ball
/// owns it until someone else touches it; reset at each stoppage.
pub fn possession(tl: &Timeline, touches: &[Touch]) -> Vec<f32> {
    let mut out = vec![0.0f32; tl.players.len()];
    let mut next = 0usize;
    let mut owner: Option<usize> = None;
    for (fi, f) in tl.frames.iter().enumerate() {
        while next < touches.len() && touches[next].frame <= fi {
            owner = Some(touches[next].player);
            next += 1;
        }
        if !f.active {
            owner = None;
            continue;
        }
        if let Some(p) = owner {
            if let Some(slot) = out.get_mut(p) {
                *slot += f.dt;
            }
        }
    }
    out
}

/// Boost figures for one player.
pub fn boost(tl: &Timeline, player: usize) -> BoostStats {
    let mut s = BoostStats::default();
    let mut weighted = 0.0f32;
    let mut time = 0.0f32;
    for f in tl.frames.iter().filter(|f| f.active) {
        let Some(Some(car)) = f.cars.get(player) else {
            continue;
        };
        time += f.dt;
        weighted += f.dt * f32::from(car.boost);
        if car.boost == 0 {
            s.seconds_empty += f.dt;
        } else if car.boost >= field::FULL_BOOST {
            s.seconds_full += f.dt;
        }
    }
    if time > 0.0 {
        s.average = weighted / time / field::BOOST_MAX * 100.0;
    }
    for p in tl.pickups.iter().filter(|p| p.player == player) {
        let before = f32::from(p.before);
        let raw_gain = p.after.map(|a| (f32::from(a) - before).max(0.0));
        let kind = field::classify_pad(p.pos, raw_gain);
        let nominal = match kind {
            Pad::Big => field::BIG_PAD_GAIN,
            Pad::Small => field::SMALL_PAD_GAIN,
        };
        // The replicated "before" can be stale (boost spent since the last
        // update), so a tank that did not end full got the whole pad.
        let gained = match p.after {
            Some(a) if a < field::FULL_BOOST => nominal,
            _ => nominal.min(field::BOOST_MAX - before),
        };
        match kind {
            Pad::Big => s.big_pads += 1,
            Pad::Small => s.small_pads += 1,
        }
        if p.before >= field::FULL_BOOST {
            s.pickups_at_full += 1;
        }
        s.collected += gained / field::BOOST_MAX * 100.0;
        s.wasted += (nominal - gained) / field::BOOST_MAX * 100.0;
    }
    s
}

/// Movement, positioning, played time and heatmap for one player.
pub fn movement_and_positioning(
    tl: &Timeline,
    player: usize,
    team: u8,
) -> (MovementStats, PositioningStats, f32, Vec<u16>) {
    let mut m = MovementStats::default();
    let mut p = PositioningStats::default();
    let mut played = 0.0f32;
    let mut ball_time = 0.0f32;
    let mut ball_dist = 0.0f32;
    let mut heat = vec![0.0f32; field::HEAT_COLS * field::HEAT_ROWS];
    for f in tl.frames.iter().filter(|f| f.active) {
        let Some(Some(car)) = f.cars.get(player) else {
            continue;
        };
        let dt = f.dt;
        played += dt;
        let speed = norm(car.vel);
        m.distance += speed * dt;
        if speed >= field::SUPERSONIC {
            m.supersonic_seconds += dt;
        }
        match field::surface(car.pos) {
            Surface::Ground => m.ground_seconds += dt,
            Surface::Wall => m.wall_seconds += dt,
            Surface::Air => m.air_seconds += dt,
        }
        match field::third(team, car.pos[1]) {
            Third::Defensive => p.defensive_third_seconds += dt,
            Third::Neutral => p.neutral_third_seconds += dt,
            Third::Offensive => p.offensive_third_seconds += dt,
        }
        if let Some(ball) = f.ball {
            if field::own_y(team, car.pos[1]) < field::own_y(team, ball.pos[1]) {
                p.behind_ball_seconds += dt;
            } else {
                p.ahead_ball_seconds += dt;
            }
            ball_time += dt;
            ball_dist += dt * dist(car.pos, ball.pos);
        }
        heat[field::heat_cell(car.pos[0], car.pos[1])] += dt;
    }
    if played > 0.0 {
        m.average_speed = m.distance / played;
    }
    if ball_time > 0.0 {
        p.average_ball_distance = ball_dist / ball_time;
    }
    let max = heat.iter().copied().fold(0.0f32, f32::max);
    let heatmap = heat
        .iter()
        .map(|v| {
            if max > 0.0 {
                (v / max * 1000.0).round() as u16
            } else {
                0
            }
        })
        .collect();
    (m, p, played, heatmap)
}

/// Every stat for the replay. Scoreboard numbers come from the header
/// (final, authoritative) when the player is listed there, else from the
/// game's network counters.
pub fn compute(tl: &Timeline, header_players: &[HeaderPlayer]) -> ReplayStats {
    let touches = detect_touches(tl);
    let poss = possession(tl, &touches);
    let fps_time = |frame: usize| tl.frames.get(frame).map(|f| f.time).unwrap_or(0.0);

    let mut demos_inflicted = vec![0u32; tl.players.len()];
    let mut demos_taken = vec![0u32; tl.players.len()];
    for d in &tl.demos {
        if let Some(a) = d.attacker {
            if let Some(x) = demos_inflicted.get_mut(a) {
                *x += 1;
            }
        }
        if let Some(x) = demos_taken.get_mut(d.victim) {
            *x += 1;
        }
    }

    let mut players: Vec<PlayerStats> = Vec::new();
    for (i, info) in tl.players.iter().enumerate() {
        let Some(team) = info.team else { continue };
        let (movement, positioning, played, heatmap) = movement_and_positioning(tl, i, team);
        let h = header_players.iter().find(|h| h.name == info.name);
        let c = info.counters;
        let pick = |header: Option<i32>, counter: Option<i32>| header.or(counter).unwrap_or(0);
        let detected_touches = touches.iter().filter(|t| t.player == i).count() as u32;
        players.push(PlayerStats {
            name: info.name.clone(),
            team,
            bot: h.is_some_and(|h| h.bot),
            score: pick(h.map(|h| h.score), c.score),
            goals: pick(h.map(|h| h.goals), c.goals),
            assists: pick(h.map(|h| h.assists), c.assists),
            saves: pick(h.map(|h| h.saves), c.saves),
            shots: pick(h.map(|h| h.shots), c.shots),
            touches: c
                .touches
                .and_then(|t| u32::try_from(t).ok())
                .unwrap_or(detected_touches),
            possession_seconds: poss.get(i).copied().unwrap_or(0.0),
            demos_inflicted: c
                .demolishes
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(demos_inflicted[i]),
            demos_taken: c
                .demolished
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(demos_taken[i]),
            played_seconds: played,
            boost: boost(tl, i),
            movement,
            positioning,
            heatmap,
        });
    }
    // Header-only players (left before the network saw them) are dropped:
    // nothing but the scoreboard would be known.

    let teams = (0..2u8)
        .map(|team| {
            let mut t = TeamStats {
                team,
                ..TeamStats::default()
            };
            for p in players.iter().filter(|p| p.team == team) {
                t.goals += p.goals;
                t.shots += p.shots;
                t.saves += p.saves;
                t.assists += p.assists;
                t.touches += p.touches;
                t.possession_seconds += p.possession_seconds;
                t.demos_inflicted += p.demos_inflicted;
                t.boost_collected += p.boost.collected;
                t.big_pads += p.boost.big_pads;
                t.small_pads += p.boost.small_pads;
                t.boost_wasted += p.boost.wasted;
                t.supersonic_seconds += p.movement.supersonic_seconds;
                t.defensive_third_seconds += p.positioning.defensive_third_seconds;
                t.neutral_third_seconds += p.positioning.neutral_third_seconds;
                t.offensive_third_seconds += p.positioning.offensive_third_seconds;
            }
            t
        })
        .collect();

    let name = |i: usize| tl.players.get(i).map(|p| p.name.clone());
    ReplayStats {
        version: STATS_VERSION,
        playlist_id: tl.playlist_id,
        active_seconds: tl.frames.iter().filter(|f| f.active).map(|f| f.dt).sum(),
        heatmap_cols: field::HEAT_COLS as u32,
        heatmap_rows: field::HEAT_ROWS as u32,
        teams,
        players,
        demos: tl
            .demos
            .iter()
            .filter_map(|d| {
                Some(DemoEvent {
                    time: fps_time(d.frame),
                    attacker: d.attacker.and_then(name),
                    victim: name(d.victim)?,
                })
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replays::timeline::{Body, CarSample, Demo, FrameSample, Pickup, PlayerInfo};

    const DT: f32 = 0.1;

    fn car(x: f32, y: f32, z: f32, speed: f32, boost: u8) -> Option<CarSample> {
        Some(CarSample {
            pos: [x, y, z],
            vel: [0.0, speed, 0.0],
            boost,
        })
    }

    fn frame(i: usize, active: bool, ball_y: f32, cars: Vec<Option<CarSample>>) -> FrameSample {
        FrameSample {
            time: i as f32 * DT,
            dt: DT,
            active,
            ball: Some(Body {
                pos: [0.0, ball_y, 93.0],
                vel: [0.0; 3],
            }),
            cars,
        }
    }

    fn two_players() -> Vec<PlayerInfo> {
        vec![
            PlayerInfo {
                name: "Blue".into(),
                team: Some(0),
                ..PlayerInfo::default()
            },
            PlayerInfo {
                name: "Orange".into(),
                team: Some(1),
                ..PlayerInfo::default()
            },
        ]
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn possession_follows_touches_and_resets_at_stoppages() {
        // 10 active frames, 2 inactive, 5 active.
        let frames: Vec<_> = (0..17)
            .map(|i| {
                frame(
                    i,
                    !(10..12).contains(&i),
                    0.0,
                    vec![
                        car(0.0, -100.0, 17.0, 0.0, 0),
                        car(0.0, 100.0, 17.0, 0.0, 0),
                    ],
                )
            })
            .collect();
        let tl = Timeline {
            players: two_players(),
            frames,
            ..Timeline::default()
        };
        let touches = [
            Touch {
                frame: 2,
                player: 0,
            },
            Touch {
                frame: 6,
                player: 1,
            },
            Touch {
                frame: 14,
                player: 0,
            },
        ];
        let p = possession(&tl, &touches);
        // Blue: frames 2..=5 (4) + 14..=16 (3); orange: 6..=9 (4), reset at 10.
        assert!(close(p[0], 0.7), "{p:?}");
        assert!(close(p[1], 0.4), "{p:?}");
    }

    fn with_ball_velocity(mut f: FrameSample, vy: f32) -> FrameSample {
        if let Some(b) = f.ball.as_mut() {
            b.vel = [0.0, vy, 0.0];
        }
        f
    }

    #[test]
    fn touches_come_from_ball_velocity_jumps_near_a_car() {
        // Blue car at y = -150, orange at y = +150, ball at 0.
        let cars = || {
            vec![
                car(0.0, -150.0, 17.0, 0.0, 0),
                car(0.0, 150.0, 17.0, 0.0, 0),
            ]
        };
        let vys = [
            0.0, 0.0, 1500.0, 1500.0, 1510.0, -900.0, -900.0, 400.0, 400.0,
        ];
        let mut frames: Vec<_> = vys
            .iter()
            .enumerate()
            .map(|(i, vy)| with_ball_velocity(frame(i, true, 0.0, cars()), *vy))
            .collect();
        // Blue is the closer car at frame 2, orange at frames 4..=5.
        frames[2].cars[0] = car(0.0, -100.0, 17.0, 0.0, 0);
        for f in &mut frames[4..=5] {
            f.cars[1] = car(0.0, 100.0, 17.0, 0.0, 0);
        }
        // Frame 7: a bounce with no car near the ball (moved far away).
        if let Some(b) = frames[7].ball.as_mut() {
            b.pos = [3000.0, 3000.0, 93.0];
        }
        if let Some(b) = frames[6].ball.as_mut() {
            b.pos = [3000.0, 3000.0, 93.0];
        }
        let tl = Timeline {
            players: two_players(),
            frames,
            ..Timeline::default()
        };
        // Frame 2: blue hits it forward; frame 5: orange sends it back.
        // Frame 4 (+10 uu/s) is gravity noise; frame 7 is a bounce.
        assert_eq!(
            detect_touches(&tl),
            vec![
                Touch {
                    frame: 2,
                    player: 0
                },
                Touch {
                    frame: 5,
                    player: 1
                }
            ]
        );
    }

    #[test]
    fn repeated_hits_by_the_same_player_are_debounced() {
        let vys = [0.0, 800.0, 0.0, 800.0, 800.0, 800.0, 800.0, 0.0];
        let frames: Vec<_> = vys
            .iter()
            .enumerate()
            .map(|(i, vy)| {
                with_ball_velocity(
                    frame(i, true, 0.0, vec![car(0.0, -150.0, 17.0, 0.0, 0)]),
                    *vy,
                )
            })
            .collect();
        let tl = Timeline {
            players: vec![two_players().remove(0)],
            frames,
            ..Timeline::default()
        };
        // Hits at 1, 2, 3 (within 0.25 s → one), then 7 (0.6 s later).
        let frames: Vec<usize> = detect_touches(&tl).iter().map(|t| t.frame).collect();
        assert_eq!(frames, vec![1, 7]);
    }

    #[test]
    fn boost_time_average_and_pads() {
        let frames: Vec<_> = (0..10)
            .map(|i| {
                let b = match i {
                    0..=3 => 0,
                    4..=5 => 255,
                    _ => 85,
                };
                frame(i, true, 0.0, vec![car(0.0, 0.0, 17.0, 0.0, b)])
            })
            .collect();
        let tl = Timeline {
            players: vec![two_players().remove(0)],
            frames,
            pickups: vec![
                // Big pad from 0: +100 %.
                Pickup {
                    frame: 4,
                    player: 0,
                    before: 0,
                    after: Some(255),
                    pos: [3072.0, -4096.0, 17.0],
                },
                // Small pad at full: entirely wasted.
                Pickup {
                    frame: 5,
                    player: 0,
                    before: 255,
                    after: Some(255),
                    pos: [0.0, 1024.0, 17.0],
                },
                // Small pad, tank not full after: the whole 12 %.
                Pickup {
                    frame: 7,
                    player: 0,
                    before: 100,
                    after: Some(120),
                    pos: [0.0, -1024.0, 17.0],
                },
            ],
            ..Timeline::default()
        };
        let b = boost(&tl, 0);
        assert!(close(b.seconds_empty, 0.4));
        assert!(close(b.seconds_full, 0.2));
        // (2 × 255 + 4 × 85) / 10 frames = 85 → 33.3 %.
        assert!(close(b.average, 85.0 / 255.0 * 100.0), "{}", b.average);
        assert_eq!((b.big_pads, b.small_pads, b.pickups_at_full), (1, 2, 1));
        assert!(close(b.collected, 112.0), "{}", b.collected);
        assert!(close(b.wasted, 12.0), "{}", b.wasted);
    }

    #[test]
    fn movement_and_positioning_split_time() {
        let frames = vec![
            frame(0, true, 0.0, vec![car(0.0, -3000.0, 17.0, 2300.0, 0)]), // ground, def, behind, supersonic
            frame(1, true, 0.0, vec![car(0.0, 0.0, 800.0, 1000.0, 0)]), // air, neutral, ahead (y = ball)
            frame(2, true, 0.0, vec![car(4090.0, 3000.0, 500.0, 0.0, 0)]), // wall, offensive, ahead
            frame(3, false, 0.0, vec![car(0.0, 0.0, 17.0, 0.0, 0)]),    // not counted
            frame(4, true, 0.0, vec![None]),                            // demolished
        ];
        let tl = Timeline {
            players: vec![two_players().remove(0)],
            frames,
            ..Timeline::default()
        };
        let (m, p, played, heat) = movement_and_positioning(&tl, 0, 0);
        assert!(close(played, 0.3));
        assert!(close(m.supersonic_seconds, 0.1));
        assert!(
            close(m.ground_seconds, 0.1) && close(m.air_seconds, 0.1) && close(m.wall_seconds, 0.1)
        );
        assert!(
            close(m.average_speed, (2300.0 + 1000.0) / 3.0),
            "{}",
            m.average_speed
        );
        assert!(close(p.defensive_third_seconds, 0.1));
        assert!(close(p.neutral_third_seconds, 0.1));
        assert!(close(p.offensive_third_seconds, 0.1));
        assert!(close(p.behind_ball_seconds, 0.1) && close(p.ahead_ball_seconds, 0.2));
        assert_eq!(heat.iter().filter(|v| **v == 1000).count(), 3);

        // Orange sees the same pitch mirrored.
        let (_, p, _, _) = movement_and_positioning(&tl, 0, 1);
        assert!(close(p.offensive_third_seconds, 0.1) && close(p.defensive_third_seconds, 0.1));
        assert!(close(p.behind_ball_seconds, 0.1));
    }

    #[test]
    fn compute_merges_header_counters_and_demos() {
        let mut players = two_players();
        players[1].counters.touches = Some(4);
        // Blue (closer) hits the ball at frame 1.
        let frames: Vec<_> = (0..5)
            .map(|i| {
                let f = frame(
                    i,
                    true,
                    0.0,
                    vec![
                        car(0.0, -100.0, 17.0, 0.0, 0),
                        car(0.0, 200.0, 17.0, 0.0, 0),
                    ],
                );
                with_ball_velocity(f, if i == 0 { 0.0 } else { 1000.0 })
            })
            .collect();
        let tl = Timeline {
            players,
            frames,
            demos: vec![Demo {
                frame: 3,
                attacker: Some(1),
                victim: 0,
            }],
            playlist_id: Some(13),
            ..Timeline::default()
        };
        let header = vec![HeaderPlayer {
            name: "Blue".into(),
            team: 0,
            goals: 2,
            score: 300,
            ..HeaderPlayer::default()
        }];
        let s = compute(&tl, &header);
        assert_eq!(s.playlist_id, Some(13));
        assert_eq!(s.players.len(), 2);
        let blue = &s.players[0];
        assert_eq!(
            (blue.goals, blue.score, blue.touches, blue.demos_taken),
            (2, 300, 1, 1)
        );
        assert_eq!(
            s.players[1].touches, 4,
            "the game's counter wins over detection"
        );
        assert_eq!(s.players[1].demos_inflicted, 1);
        assert_eq!(s.teams[0].goals, 2);
        assert_eq!(s.demos[0].attacker.as_deref(), Some("Orange"));
        assert!(close(s.active_seconds, 0.5));
        assert!(close(s.teams[0].possession_seconds, 0.4));
    }
}
