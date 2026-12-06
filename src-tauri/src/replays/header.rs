//! Replay summary from the parsed header (and the playlist from the network
//! stream): what the list and its filters need.
//!
//! The header is an Unreal property list (`ReplayName`, `MapName`, `Date`,
//! `TeamSize`, `PlayerStats`, `Goals`…). Recent replays carry neither rank
//! nor MMR. The playlist id is not in the header: it is replicated once in
//! the network stream (`ProjectX.GRI_X:ReplicatedGamePlaylist`).

use boxcars::{Attribute, HeaderProp, Replay};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct HeaderPlayer {
    pub name: String,
    /// 0 = blue, 1 = orange.
    pub team: u8,
    pub score: i32,
    pub goals: i32,
    pub assists: i32,
    pub saves: i32,
    pub shots: i32,
    pub bot: bool,
    /// `Steam`, `Epic`, `PS4`… (the `OnlinePlatform_` prefix removed).
    pub platform: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct HeaderGoal {
    /// Seconds from the start of the recording.
    pub time: f32,
    pub player: String,
    pub team: u8,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MatchResult {
    Win,
    Loss,
    Draw,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReplaySummary {
    /// Replay GUID (header `Id`, also the Epic file name); stable across
    /// renames. Falls back to the file stem.
    pub id: String,
    /// The name shown in game (`ReplayName`); unnamed replays have none.
    pub name: Option<String>,
    /// Map codename (`Stadium_P`, `cs_day_p`…).
    pub map: Option<String>,
    /// RFC 3339 (from `MatchStartEpoch`) or local `YYYY-MM-DDTHH:MM:SS`
    /// (from `Date`).
    pub date: Option<String>,
    /// `Online`, `Private`, `Tournament`, `Offline`, `Season`…
    pub match_type: Option<String>,
    /// Psyonix playlist id (13 = ranked standard…), from the network stream.
    pub playlist_id: Option<i32>,
    pub team_size: Option<i32>,
    pub blue_score: i32,
    pub orange_score: i32,
    pub duration_seconds: Option<f32>,
    pub forfeit: bool,
    /// Player who saved the replay (header `PlayerName`).
    pub local_player: Option<String>,
    pub local_team: Option<u8>,
    /// For the local player, when their team is known.
    pub result: Option<MatchResult>,
    pub players: Vec<HeaderPlayer>,
    pub goals: Vec<HeaderGoal>,
    pub build_version: Option<String>,
    /// The network stream decoded (stats are available).
    pub network_ok: bool,
}

fn prop<'a>(props: &'a [(String, HeaderProp)], key: &str) -> Option<&'a HeaderProp> {
    props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn text(p: Option<&HeaderProp>) -> Option<String> {
    p.and_then(HeaderProp::as_string)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn int(p: Option<&HeaderProp>) -> Option<i32> {
    p.and_then(HeaderProp::as_i32)
}

fn team_of(p: Option<&HeaderProp>) -> u8 {
    // Int in recent replays, `Byte { ETeam, Blue/Orange }` in some old ones.
    match p {
        Some(HeaderProp::Int(t)) => u8::from(*t == 1),
        Some(HeaderProp::Byte { value: Some(v), .. }) => {
            u8::from(v.ends_with("Orange") || v == "1")
        }
        _ => 0,
    }
}

/// `2026-11-13 22-22-45` → `2026-11-13T22:22:45`.
pub fn normalize_date(raw: &str) -> Option<String> {
    let (day, time) = raw.trim().split_once(' ')?;
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    let t = chrono::NaiveTime::parse_from_str(time, "%H-%M-%S")
        .or_else(|_| chrono::NaiveTime::parse_from_str(time, "%H:%M:%S"))
        .ok()?;
    Some(d.and_time(t).format("%Y-%m-%dT%H:%M:%S").to_string())
}

fn players(props: &[(String, HeaderProp)]) -> Vec<HeaderPlayer> {
    let Some(rows) = prop(props, "PlayerStats").and_then(HeaderProp::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let name = text(prop(row, "Name"))?;
            let platform = match prop(row, "Platform") {
                Some(HeaderProp::Byte { value: Some(v), .. }) => {
                    Some(v.trim_start_matches("OnlinePlatform_").to_owned())
                }
                _ => None,
            };
            Some(HeaderPlayer {
                name,
                team: team_of(prop(row, "Team")),
                score: int(prop(row, "Score")).unwrap_or(0),
                goals: int(prop(row, "Goals")).unwrap_or(0),
                assists: int(prop(row, "Assists")).unwrap_or(0),
                saves: int(prop(row, "Saves")).unwrap_or(0),
                shots: int(prop(row, "Shots")).unwrap_or(0),
                bot: prop(row, "bBot")
                    .and_then(HeaderProp::as_bool)
                    .unwrap_or(false),
                platform,
            })
        })
        .collect()
}

fn goals(props: &[(String, HeaderProp)], fps: f32) -> Vec<HeaderGoal> {
    let Some(rows) = prop(props, "Goals").and_then(HeaderProp::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .map(|row| HeaderGoal {
            time: int(prop(row, "frame")).unwrap_or(0) as f32 / fps,
            player: text(prop(row, "PlayerName")).unwrap_or_default(),
            team: team_of(prop(row, "PlayerTeam")),
        })
        .collect()
}

/// Result for `team` given the final score.
pub fn result_for(team: u8, blue: i32, orange: i32) -> MatchResult {
    let (own, other) = if team == 0 {
        (blue, orange)
    } else {
        (orange, blue)
    };
    match own.cmp(&other) {
        std::cmp::Ordering::Greater => MatchResult::Win,
        std::cmp::Ordering::Less => MatchResult::Loss,
        std::cmp::Ordering::Equal => MatchResult::Draw,
    }
}

/// Playlist id replicated in the network stream (first occurrence).
pub fn playlist_id(replay: &Replay) -> Option<i32> {
    let frames = &replay.network_frames.as_ref()?.frames;
    let object = replay
        .objects
        .iter()
        .position(|o| o == "ProjectX.GRI_X:ReplicatedGamePlaylist")?;
    frames
        .iter()
        .flat_map(|f| f.updated_actors.iter())
        .find(|u| usize::try_from(u.object_id.0).ok() == Some(object))
        .and_then(|u| match u.attribute {
            Attribute::Int(v) => Some(v),
            _ => None,
        })
}

/// Builds the summary of a parsed replay. `fallback_id` is used when the
/// header has no `Id` (very old replays).
pub fn summarize(replay: &Replay, fallback_id: &str) -> ReplaySummary {
    let props = &replay.properties;
    let fps = prop(props, "RecordFPS")
        .and_then(HeaderProp::as_float)
        .filter(|f| *f > 0.0)
        .unwrap_or(30.0);
    let duration = prop(props, "TotalSecondsPlayed")
        .and_then(HeaderProp::as_float)
        .filter(|s| *s > 0.0)
        .or_else(|| int(prop(props, "NumFrames")).map(|n| n as f32 / fps));
    let date = prop(props, "MatchStartEpoch")
        .and_then(HeaderProp::as_u64)
        .filter(|e| *e > 0)
        .and_then(|e| i64::try_from(e).ok())
        .and_then(|e| chrono::DateTime::<chrono::Utc>::from_timestamp(e, 0))
        .map(|d| d.to_rfc3339())
        .or_else(|| text(prop(props, "Date")).and_then(|d| normalize_date(&d)));
    let players = players(props);
    let local_player = text(prop(props, "PlayerName"));
    let local_team = local_player
        .as_deref()
        .and_then(|me| players.iter().find(|p| p.name == me))
        .map(|p| p.team);
    let blue_score = int(prop(props, "Team0Score")).unwrap_or(0);
    let orange_score = int(prop(props, "Team1Score")).unwrap_or(0);
    ReplaySummary {
        id: text(prop(props, "Id")).unwrap_or_else(|| fallback_id.to_owned()),
        name: text(prop(props, "ReplayName")),
        map: text(prop(props, "MapName")),
        date,
        match_type: text(prop(props, "MatchType")),
        playlist_id: playlist_id(replay),
        team_size: int(prop(props, "TeamSize")),
        blue_score,
        orange_score,
        duration_seconds: duration,
        forfeit: prop(props, "bForfeit")
            .and_then(HeaderProp::as_bool)
            .unwrap_or(false),
        local_team,
        result: local_team.map(|t| result_for(t, blue_score, orange_score)),
        local_player,
        goals: goals(props, fps),
        players,
        build_version: text(prop(props, "BuildVersion")),
        network_ok: replay.network_frames.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_normalized() {
        assert_eq!(
            normalize_date("2026-11-13 22-22-45").as_deref(),
            Some("2026-11-13T22:22:45")
        );
        assert_eq!(normalize_date("garbage"), None);
    }

    #[test]
    fn results_follow_the_score() {
        assert_eq!(result_for(0, 3, 1), MatchResult::Win);
        assert_eq!(result_for(1, 3, 1), MatchResult::Loss);
        assert_eq!(result_for(1, 2, 2), MatchResult::Draw);
    }

    #[test]
    fn players_and_teams_from_props() {
        let row = |name: &str, team: HeaderProp| {
            vec![
                ("Name".to_owned(), HeaderProp::Str(name.to_owned())),
                ("Team".to_owned(), team),
                ("Goals".to_owned(), HeaderProp::Int(2)),
                (
                    "Platform".to_owned(),
                    HeaderProp::Byte {
                        kind: "OnlinePlatform".into(),
                        value: Some("OnlinePlatform_Epic".into()),
                    },
                ),
            ]
        };
        let props = vec![(
            "PlayerStats".to_owned(),
            HeaderProp::Array(vec![
                row("a", HeaderProp::Int(0)),
                row(
                    "b",
                    HeaderProp::Byte {
                        kind: "ETeam".into(),
                        value: Some("ETeam_Orange".into()),
                    },
                ),
            ]),
        )];
        let ps = players(&props);
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].team, 0);
        assert_eq!(ps[1].team, 1);
        assert_eq!(ps[1].goals, 2);
        assert_eq!(ps[0].platform.as_deref(), Some("Epic"));
    }
}
