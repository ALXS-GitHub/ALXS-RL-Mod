//! One modded multiplayer session at a time: host or join a Rocket Plugin
//! game over Tailscale.
//!
//! Steps (run in the background, progress on `multi://session`):
//! 1. install the map over the Labs arena the host picked (`maps::session`;
//!    nothing is rewritten when that map is already on that arena). Joining
//!    never downloads: the page offers the download first ([`check`]);
//! 2. set up BakkesMod's RCON if the game is not running yet;
//! 3. start the game without EAC (Epic: the user picks "Launch without
//!    Anti-Cheat" in the Epic launcher, see `extras::launch`), then
//!    BakkesMod's injector (the app never injects anything itself);
//! 4. wait for BakkesMod's RCON and send `rp host <arena>` / `rp join <ip> <port>`.
//!
//! If the RCON never answers, the session ends in `Manual`: the UI shows the
//! command to type in the BakkesMod console instead.

use std::net::Ipv4Addr;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tauri_plugin_opener::OpenerExt;

use crate::base::error::{AppError, AppResult};
use crate::base::winsec::{self, SmartAppControl};
use crate::extras::launch;
use crate::game::writer::{self, Owner, Placement};
use crate::game::{install, watcher};
use crate::maps::model::{
    normalize_target, MapEntry, MapOrigin, RemoteSource, DEFAULT_TARGET, ORIGINAL,
};
use crate::maps::{library, session as maps_session};
use crate::multi::invite::{self, Invite, InviteMap};
use crate::multi::rp_options::{self, MatchOptions};
use crate::multi::tailscale::{self, TailscaleState};
use crate::multi::{bakkes_cfg, rcon};

pub const EVENT_SESSION: &str = "multi://session";

/// How long the user gets to start the game without EAC (from Epic).
const GAME_WAIT: Duration = Duration::from_secs(600);
/// How long the game + BakkesMod get to bring RCON up.
const RCON_WAIT: Duration = Duration::from_secs(240);
const RCON_POLL: Duration = Duration::from_secs(3);
/// After RCON answers, BakkesMod may still be loading its plugins.
const MENU_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Host,
    Join,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    InstallingMap,
    LaunchingGame,
    /// Waiting for the user to start the game from Epic without Anti-Cheat.
    LaunchInEpic,
    StartingBakkes,
    WaitingBakkes,
    /// The Rocket Plugin command was sent: the game should be loading.
    CommandSent,
    /// Manual hosting: the game and BakkesMod are up, the host starts the
    /// match from Rocket Plugin's window.
    HostInRocketPlugin,
    /// Automation stopped: the user types `command` in the BakkesMod console.
    Manual,
    Failed,
}

/// Something the app could not start for the user. The session goes on
/// (they can start it themselves); the UI says what to do.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum LaunchIssue {
    /// Windows refused to run BakkesMod.exe (unsigned). `smart_app_control`:
    /// Smart App Control is on, the usual culprit.
    #[serde(rename_all = "camelCase")]
    BakkesBlocked {
        smart_app_control: bool,
    },
    /// BakkesMod.exe is not in any known install folder.
    BakkesMissing,
    BakkesFailed {
        detail: String,
    },
    /// Neither the Epic launcher nor its link could be opened.
    EpicNotOpened,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiSession {
    pub id: String,
    pub role: Role,
    pub phase: Phase,
    pub map_id: Option<String>,
    pub map_name: String,
    pub target: String,
    /// `ip:port` players connect to.
    pub address: Option<String>,
    /// Host only: the code to send to friends.
    pub invite_code: Option<String>,
    /// The Rocket Plugin console command (also the manual fallback).
    pub command: Option<String>,
    /// Join only: the installed map is not the host's exact file.
    pub map_mismatch: bool,
    /// Programs the app could not start (shown, the session goes on).
    pub issues: Vec<LaunchIssue>,
    /// Why the session is `Manual` / `Failed`.
    pub message: Option<String>,
    pub started_at: DateTime<Utc>,
}

static SESSION: RwLock<Option<MultiSession>> = RwLock::new(None);
static TASK: Mutex<Option<tauri::async_runtime::JoinHandle<()>>> = Mutex::new(None);

pub fn current() -> Option<MultiSession> {
    SESSION.read().ok().and_then(|s| s.clone())
}

fn publish(app: &AppHandle) {
    let _ = app.emit(EVENT_SESSION, current());
}

/// Applies `f` if session `id` is still the current one.
fn update(app: &AppHandle, id: &str, f: impl FnOnce(&mut MultiSession)) -> bool {
    let changed = match SESSION.write() {
        Ok(mut guard) => match guard.as_mut() {
            Some(s) if s.id == id => {
                f(s);
                true
            }
            _ => false,
        },
        Err(_) => false,
    };
    if changed {
        publish(app);
    }
    changed
}

fn set_phase(app: &AppHandle, id: &str, phase: Phase) {
    update(app, id, |s| s.phase = phase);
}

fn end(app: &AppHandle, id: &str, phase: Phase, message: impl Into<String>) {
    let message = message.into();
    tracing::warn!(?phase, %message, "multiplayer session stopped");
    update(app, id, |s| {
        s.phase = phase;
        s.message = Some(message);
    });
}

/// Stops the background steps (the game, BakkesMod and the map stay as they are).
pub fn cancel(app: &AppHandle) {
    if let Ok(mut task) = TASK.lock() {
        if let Some(handle) = task.take() {
            handle.abort();
        }
    }
    if let Ok(mut guard) = SESSION.write() {
        *guard = None;
    }
    publish(app);
}

/// Checks shared by host and join, before anything is written.
fn preflight(need_tailscale: bool) -> AppResult<tailscale::TailscaleStatus> {
    let state = watcher::probe_now();
    if state.running && state.with_eac {
        return Err(AppError::Conflict(
            "Rocket League is running with Easy Anti-Cheat — close it first (modded games need the no-EAC mode)".into(),
        ));
    }
    let setup = bakkes_cfg::setup();
    if setup.data_dir.is_none() {
        return Err(AppError::NotFound("BakkesMod is not installed".into()));
    }
    if !setup.rocket_plugin_installed {
        return Err(AppError::NotFound(
            "Rocket Plugin is not installed in BakkesMod".into(),
        ));
    }
    let ts = tailscale::status();
    if need_tailscale && ts.state != TailscaleState::Running {
        return Err(AppError::Conflict(
            "Tailscale is not connected on this PC".into(),
        ));
    }
    Ok(ts)
}

fn start(
    app: &AppHandle,
    session: MultiSession,
    work: impl std::future::Future<Output = ()> + Send + 'static,
) {
    cancel(app);
    if let Ok(mut guard) = SESSION.write() {
        *guard = Some(session);
    }
    publish(app);
    let handle = tauri::async_runtime::spawn(work);
    if let Ok(mut task) = TASK.lock() {
        *task = Some(handle);
    }
}

fn new_session(role: Role, map_name: String, target: String) -> MultiSession {
    MultiSession {
        id: uuid::Uuid::new_v4().to_string(),
        role,
        phase: Phase::InstallingMap,
        map_id: None,
        map_name,
        target,
        address: None,
        invite_code: None,
        command: None,
        map_mismatch: false,
        issues: Vec::new(),
        message: None,
        started_at: Utc::now(),
    }
}

// --- host -------------------------------------------------------------------

/// `target`: the Labs arena to replace (default: the map's preferred one,
/// else Underpass). It travels in the invite code, so friends use the same.
pub fn host(
    app: &AppHandle,
    map_id: String,
    target: Option<String>,
    variant: Option<u32>,
    options: MatchOptions,
) -> AppResult<MultiSession> {
    let ts = preflight(true)?;
    let ip: Ipv4Addr = ts
        .self_ipv4
        .as_deref()
        .and_then(|ip| ip.parse().ok())
        .ok_or_else(|| AppError::Conflict("no Tailscale IPv4 address on this PC".into()))?;
    let entry = library::get(&map_id)?;
    // Original or one of the map's repaired copies; friends use the same.
    let variant = entry
        .resolve_variant(variant)
        .map_err(AppError::InvalidInput)?;
    let wanted = target
        .or_else(|| entry.preferred_target.clone())
        .unwrap_or_else(|| DEFAULT_TARGET.to_string());
    let target = normalize_target(&wanted)
        .ok_or_else(|| AppError::InvalidInput(format!("unknown Labs arena {wanted}")))?
        .to_string();
    // Validated before anything is written.
    let commands = rp_options::host_commands(
        &options,
        invite::level_name(&target),
        rp_options::read_preset,
    )?;
    let mut session = new_session(Role::Host, entry.name.clone(), target.clone());
    session.map_id = Some(map_id.clone());
    session.address = Some(format!("{ip}:{}", invite::DEFAULT_PORT));
    let id = session.id.clone();
    let returned = session.clone();
    let app2 = app.clone();
    let host_name = ts.self_name.clone();
    start(app, session, async move {
        let Some(target) = install_map(&app2, &id, &map_id, Some(target), variant).await else {
            return;
        };
        let code = invite::encode(&Invite {
            v: invite::VERSION,
            host: ip,
            port: invite::DEFAULT_PORT,
            host_name,
            map: InviteMap {
                name: entry.name.clone(),
                target: target.clone(),
                sha256: installed_sha(&map_id),
                source: remote_of(&entry).map(|r| r.0),
                remote_id: remote_of(&entry).map(|r| r.1),
                repair_version: (variant != ORIGINAL).then_some(variant),
            },
        });
        update(&app2, &id, |s| {
            s.invite_code = code.ok();
            // One console line (BakkesMod runs `;`-separated commands).
            s.command = (!commands.is_empty()).then(|| commands.join("; "));
            s.target = target.clone();
        });
        drive(app2, id, commands).await;
    });
    Ok(returned)
}

// --- join -------------------------------------------------------------------

pub fn join(app: &AppHandle, code: &str) -> AppResult<MultiSession> {
    let invite = invite::decode(code)?;
    // A tailnet address needs Tailscale here too; a LAN address does not.
    preflight(invite::is_tailnet(invite.host))?;
    let entry = find_in_library(&invite.map)?.ok_or_else(|| {
        AppError::NotFound(format!(
            "map \"{}\" is not in your library — download or import it first",
            invite.map.name
        ))
    })?;
    let variant = invite.map.repair_version.unwrap_or(ORIGINAL);
    if repair_action(invite.map.repair_version, &repaired_versions(&entry)) != RepairAction::None {
        return Err(AppError::Conflict(
            "the host plays a repaired copy you do not have yet — repair yours first (join card)"
                .into(),
        ));
    }
    let mut session = new_session(
        Role::Join,
        invite.map.name.clone(),
        invite.map.target.clone(),
    );
    session.address = Some(format!("{}:{}", invite.host, invite.port));
    let command = invite::join_command(invite.host, invite.port);
    session.command = Some(command.clone());
    session.map_id = Some(entry.id.clone());
    let id = session.id.clone();
    let returned = session.clone();
    let app2 = app.clone();
    start(app, session, async move {
        if install_map(
            &app2,
            &id,
            &entry.id,
            Some(invite.map.target.clone()),
            variant,
        )
        .await
        .is_none()
        {
            return;
        }
        let mismatch = match (&invite.map.sha256, installed_sha(&entry.id)) {
            (Some(theirs), Some(ours)) => !theirs.eq_ignore_ascii_case(&ours),
            _ => false,
        };
        update(&app2, &id, |s| s.map_mismatch = mismatch);
        drive(app2, id, vec![command]).await;
    });
    Ok(returned)
}

fn remote_of(entry: &MapEntry) -> Option<(RemoteSource, String)> {
    match &entry.origin {
        MapOrigin::Remote {
            source, remote_id, ..
        } => Some((*source, remote_id.clone())),
        _ => None,
    }
}

/// Library match by source id, then by name (hashing every map would read
/// hundreds of MB; the installed file's hash is compared afterwards).
fn find_in_library(map: &InviteMap) -> AppResult<Option<MapEntry>> {
    let maps = library::list()?;
    let by_remote = |e: &&MapEntry| match (&map.source, &map.remote_id, remote_of(e)) {
        (Some(src), Some(rid), Some((s, r))) => *src == s && *rid == r,
        _ => false,
    };
    Ok(maps.iter().find(by_remote).cloned().or_else(|| {
        maps.iter()
            .find(|e| e.name.trim().eq_ignore_ascii_case(map.name.trim()))
            .cloned()
    }))
}

/// What the join card shows before anything happens.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteCheck {
    pub invite: Invite,
    /// The matching map of the library, if any.
    pub library_map_id: Option<String>,
    pub library_map_name: Option<String>,
    /// That map, in the host's variant, is already installed over the
    /// invite's arena: nothing to write.
    pub already_on_arena: bool,
    /// Missing but downloadable from bakkesplugins (offered, never automatic).
    pub downloadable: bool,
    /// What the library map needs to match the host's repair state.
    pub repair_action: RepairAction,
}

/// Joining needs the same file as the host: the original (always kept) or
/// the copy repaired with the host's mapping version.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum RepairAction {
    None,
    /// Create the copy repaired with this mapping version.
    Repair {
        version: u32,
    },
    /// The host used a mapping this app does not ship: update the app.
    Unavailable {
        version: u32,
    },
}

pub(crate) fn repair_action(host: Option<u32>, mine: &[u32]) -> RepairAction {
    match host {
        None => RepairAction::None,
        Some(h) if mine.contains(&h) => RepairAction::None,
        Some(h) if crate::maps::repair::mapping(h).is_err() => {
            RepairAction::Unavailable { version: h }
        }
        Some(h) => RepairAction::Repair { version: h },
    }
}

fn repaired_versions(entry: &MapEntry) -> Vec<u32> {
    entry.repairs.iter().map(|r| r.version).collect()
}

/// Reads an invite and looks the map up in the library. Blocking.
pub fn check(code: &str) -> AppResult<InviteCheck> {
    let invite = invite::decode(code)?;
    let entry = find_in_library(&invite.map)?;
    let host_variant = invite.map.repair_version.unwrap_or(ORIGINAL);
    let already_on_arena = match (&entry, maps_session::current()) {
        (Some(e), Some(s)) => {
            s.map_id == e.id
                && s.variant == host_variant
                && s.target.eq_ignore_ascii_case(&invite.map.target)
        }
        _ => false,
    };
    let downloadable = entry.is_none()
        && invite.map.source == Some(RemoteSource::BakkesPlugins)
        && invite.map.remote_id.is_some();
    let repair_action = match &entry {
        Some(e) => repair_action(invite.map.repair_version, &repaired_versions(e)),
        None => RepairAction::None,
    };
    Ok(InviteCheck {
        repair_action,
        library_map_id: entry.as_ref().map(|e| e.id.clone()),
        library_map_name: entry.map(|e| e.name),
        already_on_arena,
        downloadable,
        invite,
    })
}

/// SHA-256 of the map package the write layer installed for `map_id`.
fn installed_sha(map_id: &str) -> Option<String> {
    writer::entries_for(Owner::Maps)
        .ok()?
        .into_iter()
        .find(|e| e.tag == map_id && e.placement == Placement::RootReplace)
        .map(|e| e.written_sha256)
}

/// Installs the map (unless the same map is already on that arena) as a
/// normal, persistent map install: it stays in place (and in the active mods
/// panel) after the game closes, until the user removes it — never the
/// "play offline" mode that restores the stock arena on exit.
/// Returns the arena it replaces, or `None` after ending the session.
async fn install_map(
    app: &AppHandle,
    id: &str,
    map_id: &str,
    target: Option<String>,
    variant: u32,
) -> Option<String> {
    set_phase(app, id, Phase::InstallingMap);
    if let Some(s) = maps_session::current() {
        let same_target = target
            .as_deref()
            .is_none_or(|t| t.eq_ignore_ascii_case(&s.target));
        if s.map_id == map_id && same_target && s.variant == variant {
            if let Err(err) = maps_session::make_persistent() {
                tracing::warn!(%err, "could not keep the map installed after the game");
            }
            return Some(s.target);
        }
    }
    match maps_session::activate(app, map_id, target, false, Some(variant)).await {
        Ok(s) => Some(s.target),
        Err(err) => {
            end(app, id, Phase::Failed, err.to_string());
            None
        }
    }
}

fn add_issue(app: &AppHandle, id: &str, issue: LaunchIssue) {
    tracing::warn!(?issue, "multiplayer launch issue");
    update(app, id, |s| {
        if !s.issues.contains(&issue) {
            s.issues.push(issue);
        }
    });
}

/// Starts BakkesMod's injector. A plain spawn first; if Windows refuses it
/// for another reason than application control (e.g. "run as administrator"
/// set on the exe: error 740), retried through the shell, which handles
/// elevation. Returns the issue to show when it did not start.
pub fn start_injector(app: &AppHandle) -> Option<LaunchIssue> {
    let Some(path) = bakkes_cfg::injector_path() else {
        return Some(LaunchIssue::BakkesMissing);
    };
    let mut cmd = std::process::Command::new(&path);
    if let Some(dir) = path.parent() {
        cmd.current_dir(dir);
    }
    let err = match cmd.spawn() {
        Ok(_) => {
            tracing::info!(exe = %path.display(), "BakkesMod started");
            return None;
        }
        Err(err) => err,
    };
    if winsec::blocked_by_policy(&err) {
        return Some(blocked_issue());
    }
    tracing::warn!(%err, exe = %path.display(), "BakkesMod spawn failed, retrying through the shell");
    match app.opener().open_path(path.to_string_lossy(), None::<&str>) {
        Ok(()) => {
            tracing::info!(exe = %path.display(), "BakkesMod started through the shell");
            None
        }
        Err(shell_err) => Some(LaunchIssue::BakkesFailed {
            detail: format!("{err} / {shell_err}"),
        }),
    }
}

fn blocked_issue() -> LaunchIssue {
    LaunchIssue::BakkesBlocked {
        smart_app_control: winsec::smart_app_control() == SmartAppControl::On,
    }
}

/// Game → BakkesMod → RCON → `commands` (none: manual hosting from Rocket
/// Plugin's window, no RCON needed).
async fn drive(app: AppHandle, id: String, commands: Vec<String>) {
    let manual = |app: &AppHandle, msg: &str| end(app, &id, Phase::Manual, msg);

    // RCON can only be (re)configured before BakkesMod loads.
    let was_running = watcher::probe_now().running;
    let password = if was_running {
        bakkes_cfg::rcon_password()
    } else {
        match tauri::async_runtime::spawn_blocking(bakkes_cfg::apply).await {
            Ok(Ok(pw)) => Some(pw),
            Ok(Err(err)) => {
                tracing::warn!(%err, "could not set up BakkesMod RCON");
                None
            }
            Err(_) => None,
        }
    };

    // BakkesMod's injector first: it waits for the game and injects as soon
    // as a no-EAC game is up. No phase of its own while the game is not
    // running (the user may have to act in Epic meanwhile).
    if !bakkes_cfg::injector_running() {
        if let Some(issue) = start_injector(&app) {
            add_issue(&app, &id, issue);
        }
    }

    if !was_running {
        set_phase(&app, &id, Phase::LaunchingGame);
        match install::current_install(&app).and_then(|rl| launch::start_no_eac(&app, &rl)) {
            Ok(launch::NoEacStart::InEpic { launcher_opened }) => {
                if !launcher_opened {
                    add_issue(&app, &id, LaunchIssue::EpicNotOpened);
                }
                set_phase(&app, &id, Phase::LaunchInEpic);
            }
            Ok(launch::NoEacStart::Spawned(_)) => {}
            Err(err) => return end(&app, &id, Phase::Failed, err.to_string()),
        }
    }

    // A no-EAC game, seen twice in a row (a start can relaunch itself once).
    let deadline = tokio::time::Instant::now() + GAME_WAIT;
    let mut no_eac_seen = 0;
    loop {
        let state = watcher::probe_now();
        if state.running && state.with_eac {
            return end(
                &app,
                &id,
                Phase::Failed,
                "Rocket League runs with Easy Anti-Cheat: close it, then start it with \"Launch without Anti-Cheat\" (Epic: ⋯ next to Rocket League)",
            );
        }
        no_eac_seen = if state.running { no_eac_seen + 1 } else { 0 };
        if no_eac_seen >= 2 {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return end(
                &app,
                &id,
                Phase::Failed,
                "Rocket League was not started without Anti-Cheat",
            );
        }
        tokio::time::sleep(RCON_POLL).await;
    }

    set_phase(&app, &id, Phase::StartingBakkes);
    if commands.is_empty() {
        return set_phase(&app, &id, Phase::HostInRocketPlugin);
    }

    let Some(password) = password else {
        return manual(
            &app,
            "The game was already running before the app set up BakkesMod's remote control — type the command in the BakkesMod console (F6), or restart the game",
        );
    };
    let port = bakkes_cfg::data_dir()
        .map(|d| bakkes_cfg::rcon_port(&d))
        .unwrap_or(bakkes_cfg::DEFAULT_RCON_PORT);

    set_phase(&app, &id, Phase::WaitingBakkes);
    let deadline = tokio::time::Instant::now() + RCON_WAIT;
    loop {
        let state = watcher::probe_now();
        if !state.running {
            return end(&app, &id, Phase::Failed, "Rocket League was closed");
        }
        if state.running && rcon::reachable(port).await {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return manual(
                &app,
                "BakkesMod did not answer — check it is injected (green in its window), then type the command in its console (F6)",
            );
        }
        tokio::time::sleep(RCON_POLL).await;
    }
    tokio::time::sleep(MENU_GRACE).await;
    match rcon::send(port, &password, &commands).await {
        Ok(()) => set_phase(&app, &id, Phase::CommandSent),
        Err(err) => manual(&app, &err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repair_actions() {
        assert_eq!(repair_action(None, &[]), RepairAction::None);
        // The original is always kept: nothing to do when the host uses it.
        assert_eq!(repair_action(None, &[1]), RepairAction::None);
        assert_eq!(repair_action(Some(1), &[1]), RepairAction::None);
        assert_eq!(
            repair_action(Some(1), &[]),
            RepairAction::Repair { version: 1 }
        );
        assert_eq!(
            repair_action(Some(999), &[1]),
            RepairAction::Unavailable { version: 999 }
        );
    }
}
