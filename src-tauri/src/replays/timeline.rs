//! Compact timeline extracted from the decoded network frames: who played,
//! where every car and the ball were on each frame, and the events the
//! stats need (boost pickups, demolitions, goals) plus the game's own
//! per-player counters.
//!
//! Network notes (see `docs_rl/replay_stats.md`):
//! - Positions/velocities come from `RBActor_TA:ReplicatedRBState`, sent only
//!   when they change enough: values are carried forward between updates.
//! - Every keyframe (10 s) re-announces all actors with the same ids and
//!   re-sends their attributes: events are only taken on a value change so
//!   re-sends never count twice.
//! - The match state (`GameEvent_TA:ReplicatedStateName`) is an index into
//!   the replay's name table: "Active" is live play, "Countdown" the
//!   kickoff countdown, "PostGoalScored" the goal celebration.
//! - Boost pickups come from the pads (`VehiclePickup_TA:NewReplicatedPickupData`,
//!   instigator = car): the boost component's `grant_count` is not
//!   replicated for the player who recorded the replay.
//! - A demolished car loses its player link before the demolition
//!   attribute arrives: cars remember their last player.

use std::collections::{HashMap, HashSet};

use boxcars::{Attribute, Replay};

pub type Vec3 = [f32; 3];

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Body {
    pub pos: Vec3,
    pub vel: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CarSample {
    pub pos: Vec3,
    pub vel: Vec3,
    /// Raw replicated boost, 0..=255 (255 = 100 %).
    pub boost: u8,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrameSample {
    pub time: f32,
    pub dt: f32,
    /// Live play (ball in play, not countdown or goal celebration).
    pub active: bool,
    pub ball: Option<Body>,
    /// One slot per player (index into `Timeline::players`).
    pub cars: Vec<Option<CarSample>>,
}

/// The game's own end-of-match counters for a player (`PRI_TA:*`). Some
/// (touches, pickups, times demolished) only exist in recent builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counters {
    pub score: Option<i32>,
    pub goals: Option<i32>,
    pub assists: Option<i32>,
    pub saves: Option<i32>,
    pub shots: Option<i32>,
    pub touches: Option<i32>,
    pub demolishes: Option<i32>,
    pub demolished: Option<i32>,
    pub boost_pickups: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlayerInfo {
    pub name: String,
    /// 0 = blue, 1 = orange; `None` for spectators.
    pub team: Option<u8>,
    pub counters: Counters,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pickup {
    pub frame: usize,
    pub player: usize,
    /// Boost before the pickup (0..=255, last replicated value).
    pub before: u8,
    /// Boost replicated in the same frame, when there was an update.
    pub after: Option<u8>,
    pub pos: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Demo {
    pub frame: usize,
    pub attacker: Option<usize>,
    pub victim: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Goal {
    pub frame: usize,
    pub scoring_team: u8,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Timeline {
    pub players: Vec<PlayerInfo>,
    pub frames: Vec<FrameSample>,
    pub pickups: Vec<Pickup>,
    pub demos: Vec<Demo>,
    pub goals: Vec<Goal>,
    pub playlist_id: Option<i32>,
}

/// Longest frame step counted (the stream skips the goal replays).
const MAX_DT: f32 = 0.25;
/// Pad state meaning "available again".
const PAD_AVAILABLE: u8 = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arch {
    Ball,
    Car,
    Boost,
    Team(u8),
    Pri,
    Pad,
    Other,
}

fn arch_of(name: &str) -> Arch {
    if name.starts_with("Archetypes.Ball.") {
        Arch::Ball
    } else if name.starts_with("Archetypes.Car.") || name.ends_with(":CarArchetype") {
        Arch::Car
    } else if name == "Archetypes.CarComponents.CarComponent_Boost" {
        Arch::Boost
    } else if name.starts_with("Archetypes.Teams.Team") {
        Arch::Team(u8::from(name.ends_with('1')))
    } else if name == "TAGame.Default__PRI_TA" {
        Arch::Pri
    } else if name.contains("VehiclePickup_Boost_TA") {
        Arch::Pad
    } else {
        Arch::Other
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum CounterKind {
    Score,
    Goals,
    Assists,
    Saves,
    Shots,
    Touches,
    Demolishes,
    Demolished,
    BoostPickups,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attr {
    PlayerName,
    PriTeam,
    Counter(CounterKind),
    PawnPri,
    TeamPaint,
    Vehicle,
    BoostStruct,
    BoostByte,
    RigidBody,
    PadPickup,
    Demolish,
    StateName,
    ScoredOn,
    Playlist,
    Other,
}

fn attr_of(name: &str) -> Attr {
    use CounterKind as C;
    match name {
        "Engine.PlayerReplicationInfo:PlayerName" => Attr::PlayerName,
        "Engine.PlayerReplicationInfo:Team" => Attr::PriTeam,
        "TAGame.PRI_TA:MatchScore" => Attr::Counter(C::Score),
        "TAGame.PRI_TA:MatchGoals" => Attr::Counter(C::Goals),
        "TAGame.PRI_TA:MatchAssists" => Attr::Counter(C::Assists),
        "TAGame.PRI_TA:MatchSaves" => Attr::Counter(C::Saves),
        "TAGame.PRI_TA:MatchShots" => Attr::Counter(C::Shots),
        "TAGame.PRI_TA:BallTouches" => Attr::Counter(C::Touches),
        "TAGame.PRI_TA:MatchDemolishes" => Attr::Counter(C::Demolishes),
        "TAGame.PRI_TA:MatchTimesDemolished" => Attr::Counter(C::Demolished),
        "TAGame.PRI_TA:BoostPickups" => Attr::Counter(C::BoostPickups),
        "Engine.Pawn:PlayerReplicationInfo" => Attr::PawnPri,
        "TAGame.Car_TA:TeamPaint" => Attr::TeamPaint,
        "TAGame.CarComponent_TA:Vehicle" => Attr::Vehicle,
        "TAGame.CarComponent_Boost_TA:ReplicatedBoost" => Attr::BoostStruct,
        "TAGame.CarComponent_Boost_TA:ReplicatedBoostAmount" => Attr::BoostByte,
        "TAGame.RBActor_TA:ReplicatedRBState" => Attr::RigidBody,
        "TAGame.VehiclePickup_TA:NewReplicatedPickupData"
        | "TAGame.VehiclePickup_TA:ReplicatedPickupData" => Attr::PadPickup,
        "TAGame.Car_TA:ReplicatedDemolish"
        | "TAGame.Car_TA:ReplicatedDemolishExtended"
        | "TAGame.Car_TA:ReplicatedDemolish_CustomFX"
        | "TAGame.Car_TA:ReplicatedDemolishGoalExplosion" => Attr::Demolish,
        "TAGame.GameEvent_TA:ReplicatedStateName" => Attr::StateName,
        "TAGame.GameEvent_Soccar_TA:ReplicatedScoredOnTeam" => Attr::ScoredOn,
        "ProjectX.GRI_X:ReplicatedGamePlaylist" => Attr::Playlist,
        _ => Attr::Other,
    }
}

#[derive(Debug, Clone, Default)]
struct PriState {
    name: Option<String>,
    team_actor: Option<i32>,
    player: Option<usize>,
    counters: HashMap<CounterKind, i32>,
}

#[derive(Debug, Clone, Default)]
struct CarState {
    /// Current driver's PRI (cleared when the car is left / demolished).
    pri: Option<i32>,
    /// Last known player: kept after `pri` is cleared.
    player: Option<usize>,
    paint_team: Option<u8>,
    body: Option<Body>,
    demolished: bool,
}

#[derive(Debug, Clone, Default)]
struct BoostState {
    vehicle: Option<i32>,
    amount: u8,
    /// Updated during the current frame.
    fresh: bool,
}

#[derive(Debug, Clone)]
enum Actor {
    /// Last rigid body, sleeping flag.
    Ball(Option<Body>, bool),
    Car(CarState),
    Boost(BoostState),
    Team(u8),
    Pri(PriState),
    /// Last pad state seen.
    Pad(Option<u8>),
    Other,
}

impl Actor {
    fn new(arch: Arch) -> Self {
        match arch {
            Arch::Ball => Actor::Ball(None, true),
            Arch::Car => Actor::Car(CarState::default()),
            Arch::Boost => Actor::Boost(BoostState {
                amount: 85, // kickoff boost (33 %)
                ..BoostState::default()
            }),
            Arch::Team(t) => Actor::Team(t),
            Arch::Pri => Actor::Pri(PriState::default()),
            Arch::Pad => Actor::Pad(None),
            Arch::Other => Actor::Other,
        }
    }
    fn arch(&self) -> Arch {
        match self {
            Actor::Ball(..) => Arch::Ball,
            Actor::Car(_) => Arch::Car,
            Actor::Boost(_) => Arch::Boost,
            Actor::Team(t) => Arch::Team(*t),
            Actor::Pri(_) => Arch::Pri,
            Actor::Pad(_) => Arch::Pad,
            Actor::Other => Arch::Other,
        }
    }
}

fn body_of(rb: &boxcars::RigidBody) -> Body {
    let v = |o: Option<boxcars::Vector3f>| o.map(|v| [v.x, v.y, v.z]).unwrap_or([0.0; 3]);
    Body {
        pos: [rb.location.x, rb.location.y, rb.location.z],
        vel: v(rb.linear_velocity),
    }
}

fn pri_player(actors: &HashMap<i32, Actor>, pri: Option<i32>) -> Option<usize> {
    match actors.get(&pri?) {
        Some(Actor::Pri(p)) => p.player,
        _ => None,
    }
}

fn car_player(actors: &HashMap<i32, Actor>, car: i32) -> Option<usize> {
    match actors.get(&car) {
        Some(Actor::Car(c)) => pri_player(actors, c.pri).or(c.player),
        _ => None,
    }
}

/// Walks the decoded network frames once. `None` when the replay has no
/// network data.
pub fn extract(replay: &Replay) -> Option<Timeline> {
    let frames = &replay.network_frames.as_ref()?.frames;
    let arch: Vec<Arch> = replay.objects.iter().map(|o| arch_of(o)).collect();
    let attr: Vec<Attr> = replay.objects.iter().map(|o| attr_of(o)).collect();
    let arch_at = |id: boxcars::ObjectId| {
        usize::try_from(id.0)
            .ok()
            .and_then(|i| arch.get(i))
            .copied()
            .unwrap_or(Arch::Other)
    };
    let attr_at = |id: boxcars::ObjectId| {
        usize::try_from(id.0)
            .ok()
            .and_then(|i| attr.get(i))
            .copied()
            .unwrap_or(Attr::Other)
    };

    let mut actors: HashMap<i32, Actor> = HashMap::new();
    let mut players: Vec<PlayerInfo> = Vec::new();
    let mut player_keys: HashMap<String, usize> = HashMap::new();
    let mut tl = Timeline::default();
    let mut state_name: Option<String> = None;
    let mut scored_on: Option<u8> = None;
    // Car actor ids that took a pad this frame.
    let mut pad_takers: Vec<i32> = Vec::new();
    // Boost per car at the end of the previous frame.
    let mut prev_boost: HashMap<i32, u8> = HashMap::new();

    for (fi, frame) in frames.iter().enumerate() {
        for id in &frame.deleted_actors {
            actors.remove(&id.0);
        }
        for na in &frame.new_actors {
            let a = arch_at(na.object_id);
            // Keyframes re-announce live actors: keep their state.
            let keep = actors
                .get(&na.actor_id.0)
                .is_some_and(|cur| cur.arch() == a);
            if !keep {
                actors.insert(na.actor_id.0, Actor::new(a));
            }
        }
        for a in actors.values_mut() {
            if let Actor::Boost(b) = a {
                b.fresh = false;
            }
        }

        for u in &frame.updated_actors {
            let kind = attr_at(u.object_id);
            match (kind, &u.attribute) {
                (Attr::Other, _) => {}
                (Attr::StateName, Attribute::Int(i)) => {
                    state_name = usize::try_from(*i)
                        .ok()
                        .and_then(|i| replay.names.get(i))
                        .cloned();
                }
                (Attr::ScoredOn, Attribute::Byte(team)) => {
                    let now = (*team <= 1).then_some(*team);
                    if let Some(t) = now {
                        if scored_on != Some(t) {
                            tl.goals.push(Goal {
                                frame: fi,
                                scoring_team: 1 - t,
                            });
                        }
                    }
                    scored_on = now;
                }
                (Attr::Playlist, Attribute::Int(p)) => {
                    tl.playlist_id.get_or_insert(*p);
                }
                (Attr::Demolish, attribute) => {
                    let pair = match attribute {
                        Attribute::Demolish(d) => Some((d.attacker.0, d.victim.0)),
                        Attribute::DemolishExtended(d) => {
                            Some((d.attacker.actor.0, d.victim.actor.0))
                        }
                        Attribute::DemolishFx(d) => Some((d.attacker.0, d.victim.0)),
                        _ => None,
                    };
                    let Some((attacker, victim)) = pair else {
                        continue;
                    };
                    let fresh = matches!(actors.get(&victim), Some(Actor::Car(c)) if !c.demolished);
                    if let (true, Some(v)) = (fresh, car_player(&actors, victim)) {
                        tl.demos.push(Demo {
                            frame: fi,
                            attacker: car_player(&actors, attacker),
                            victim: v,
                        });
                        if let Some(Actor::Car(c)) = actors.get_mut(&victim) {
                            c.demolished = true;
                        }
                    }
                }
                _ => apply_actor_update(
                    &mut actors,
                    u.actor_id.0,
                    kind,
                    &u.attribute,
                    &mut pad_takers,
                ),
            }
        }

        register_players(&mut actors, &mut players, &mut player_keys);

        // Counters (absolute values; the last one is the final score).
        for a in actors.values() {
            let Actor::Pri(p) = a else { continue };
            let Some(player) = p.player else { continue };
            let c = &mut players[player].counters;
            for (kind, value) in &p.counters {
                let v = Some(*value);
                match kind {
                    CounterKind::Score => c.score = v,
                    CounterKind::Goals => c.goals = v,
                    CounterKind::Assists => c.assists = v,
                    CounterKind::Saves => c.saves = v,
                    CounterKind::Shots => c.shots = v,
                    CounterKind::Touches => c.touches = v,
                    CounterKind::Demolishes => c.demolishes = v,
                    CounterKind::Demolished => c.demolished = v,
                    CounterKind::BoostPickups => c.boost_pickups = v,
                }
            }
        }

        // Boost per car, the ball, then one sample per player.
        let mut car_boost: HashMap<i32, u8> = HashMap::new();
        let mut boost_fresh: HashSet<i32> = HashSet::new();
        let mut ball: Option<(Body, bool)> = None;
        for a in actors.values() {
            match a {
                Actor::Boost(b) => {
                    if let Some(v) = b.vehicle {
                        car_boost.insert(v, b.amount);
                        if b.fresh {
                            boost_fresh.insert(v);
                        }
                    }
                }
                Actor::Ball(Some(body), sleeping) if ball.is_none() => {
                    ball = Some((*body, *sleeping))
                }
                _ => {}
            }
        }
        let car_ids: Vec<i32> = actors
            .iter()
            .filter(|(_, a)| matches!(a, Actor::Car(_)))
            .map(|(id, _)| *id)
            .collect();
        let mut cars: Vec<Option<CarSample>> = vec![None; players.len()];
        for id in car_ids {
            let driver = match actors.get(&id) {
                Some(Actor::Car(c)) => pri_player(&actors, c.pri),
                _ => None,
            };
            let Some(Actor::Car(c)) = actors.get_mut(&id) else {
                continue;
            };
            if driver.is_some() {
                c.player = driver;
            }
            let (Some(player), Some(body)) = (driver, c.body) else {
                continue;
            };
            if c.demolished {
                continue;
            }
            if players[player].team.is_none() {
                players[player].team = c.paint_team;
            }
            cars[player] = Some(CarSample {
                pos: body.pos,
                vel: body.vel,
                boost: car_boost.get(&id).copied().unwrap_or(0),
            });
        }

        // Pads taken this frame.
        for car in pad_takers.drain(..) {
            let Some(player) = car_player(&actors, car) else {
                continue;
            };
            let Some(Actor::Car(c)) = actors.get(&car) else {
                continue;
            };
            tl.pickups.push(Pickup {
                frame: fi,
                player,
                before: prev_boost
                    .get(&car)
                    .or_else(|| car_boost.get(&car))
                    .copied()
                    .unwrap_or(0),
                after: boost_fresh
                    .contains(&car)
                    .then(|| car_boost.get(&car).copied())
                    .flatten(),
                pos: c.body.map(|b| b.pos).unwrap_or([f32::MAX; 3]),
            });
        }
        prev_boost = car_boost;

        let active = match (ball, state_name.as_deref()) {
            (None, _) => false,
            (Some(_), Some(s)) => s == "Active",
            // Old replays without the state: ball awake, no goal pending.
            (Some((_, sleeping)), None) => !sleeping && scored_on.is_none(),
        };
        tl.frames.push(FrameSample {
            time: frame.time,
            dt: frame.delta.clamp(0.0, MAX_DT),
            active,
            ball: ball.map(|(b, _)| b),
            cars,
        });
    }

    // Samples taken before a player was known are shorter: pad them.
    let n = players.len();
    for f in &mut tl.frames {
        f.cars.resize(n, None);
    }
    tl.players = players;
    Some(tl)
}

/// Gives every named PRI a player row (keyed by name, so a reconnecting
/// player keeps one row) and keeps the team up to date.
fn register_players(
    actors: &mut HashMap<i32, Actor>,
    players: &mut Vec<PlayerInfo>,
    keys: &mut HashMap<String, usize>,
) {
    type PriRow = (i32, Option<String>, Option<i32>, Option<usize>);
    let pris: Vec<PriRow> = actors
        .iter()
        .filter_map(|(id, a)| match a {
            Actor::Pri(p) => Some((*id, p.name.clone(), p.team_actor, p.player)),
            _ => None,
        })
        .collect();
    for (id, name, team_actor, assigned) in pris {
        let team = team_actor.and_then(|t| match actors.get(&t) {
            Some(Actor::Team(n)) => Some(*n),
            _ => None,
        });
        let idx = match (assigned, name) {
            (Some(i), _) => i,
            (None, Some(name)) => {
                let i = *keys.entry(name.clone()).or_insert_with(|| {
                    players.push(PlayerInfo {
                        name,
                        ..PlayerInfo::default()
                    });
                    players.len() - 1
                });
                if let Some(Actor::Pri(p)) = actors.get_mut(&id) {
                    p.player = Some(i);
                }
                i
            }
            (None, None) => continue,
        };
        if let Some(t) = team {
            players[idx].team = Some(t);
        }
    }
}

fn apply_actor_update(
    actors: &mut HashMap<i32, Actor>,
    id: i32,
    kind: Attr,
    attribute: &Attribute,
    pad_takers: &mut Vec<i32>,
) {
    let Some(actor) = actors.get_mut(&id) else {
        return;
    };
    match (actor, kind, attribute) {
        (Actor::Pri(p), Attr::PlayerName, Attribute::String(s)) => p.name = Some(s.clone()),
        (Actor::Pri(p), Attr::PriTeam, Attribute::ActiveActor(a)) => {
            p.team_actor = a.active.then_some(a.actor.0);
        }
        (Actor::Pri(p), Attr::Counter(k), Attribute::Int(v)) => {
            p.counters.insert(k, *v);
        }
        (Actor::Car(c), Attr::PawnPri, Attribute::ActiveActor(a)) => {
            c.pri = a.active.then_some(a.actor.0);
        }
        (Actor::Car(c), Attr::TeamPaint, Attribute::TeamPaint(tp)) => {
            c.paint_team = (tp.team <= 1).then_some(tp.team);
        }
        (Actor::Car(c), Attr::RigidBody, Attribute::RigidBody(rb)) => c.body = Some(body_of(rb)),
        (Actor::Ball(body, sleeping), Attr::RigidBody, Attribute::RigidBody(rb)) => {
            *body = Some(body_of(rb));
            *sleeping = rb.sleeping;
        }
        (Actor::Boost(b), Attr::Vehicle, Attribute::ActiveActor(a)) => {
            b.vehicle = a.active.then_some(a.actor.0);
        }
        (Actor::Boost(b), Attr::BoostStruct, Attribute::ReplicatedBoost(r)) => {
            b.amount = r.boost_amount;
            b.fresh = true;
        }
        (Actor::Boost(b), Attr::BoostByte, Attribute::Byte(v)) => {
            b.amount = *v;
            b.fresh = true;
        }
        (Actor::Pad(last), Attr::PadPickup, attribute) => {
            let (instigator, state) = match attribute {
                Attribute::PickupNew(p) => (p.instigator, p.picked_up),
                Attribute::Pickup(p) => (p.instigator, if p.picked_up { 1 } else { PAD_AVAILABLE }),
                _ => return,
            };
            // Keyframe re-sends repeat the last state: only a change counts.
            if *last != Some(state) {
                *last = Some(state);
                if let (Some(car), true) = (instigator, state != PAD_AVAILABLE) {
                    pad_takers.push(car.0);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archetypes_and_attributes_are_classified() {
        assert_eq!(arch_of("Archetypes.Ball.Ball_Default"), Arch::Ball);
        assert_eq!(arch_of("Archetypes.Car.Car_Default"), Arch::Car);
        assert_eq!(arch_of("Archetypes.Teams.Team1"), Arch::Team(1));
        assert_eq!(
            arch_of("cs_p.TheWorld:PersistentLevel.VehiclePickup_Boost_TA_12"),
            Arch::Pad
        );
        assert_eq!(
            attr_of("TAGame.PRI_TA:BallTouches"),
            Attr::Counter(CounterKind::Touches)
        );
        assert_eq!(
            attr_of("TAGame.Car_TA:ReplicatedDemolishExtended"),
            Attr::Demolish
        );
        assert_eq!(attr_of("Engine.Actor:bHidden"), Attr::Other);
    }

    #[test]
    fn pad_pickups_count_once_per_change() {
        let mut actors = HashMap::from([(7, Actor::Pad(None))]);
        let mut takers = Vec::new();
        let taken = Attribute::PickupNew(boxcars::PickupNew {
            instigator: Some(boxcars::ActorId(3)),
            picked_up: 1,
        });
        let back = Attribute::PickupNew(boxcars::PickupNew {
            instigator: None,
            picked_up: PAD_AVAILABLE,
        });
        apply_actor_update(&mut actors, 7, Attr::PadPickup, &taken, &mut takers);
        // Keyframe re-send of the same state.
        apply_actor_update(&mut actors, 7, Attr::PadPickup, &taken, &mut takers);
        apply_actor_update(&mut actors, 7, Attr::PadPickup, &back, &mut takers);
        apply_actor_update(&mut actors, 7, Attr::PadPickup, &taken, &mut takers);
        assert_eq!(takers, vec![3, 3]);
    }
}
