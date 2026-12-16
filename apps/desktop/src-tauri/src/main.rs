#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use roktan_core::Id;
use roktan_domain::AutomationAction;
use roktan_host::RoktanHost;
use roktan_integration::IntegrationState;
use roktan_obs::ObsAdapterConfig;
use serde::Serialize;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager, State};

const WORKSPACE_FILE: &str = "workspace-id";

struct DesktopState {
    host: Mutex<RoktanHost>,
}

#[derive(Serialize)]
struct ObsStatus {
    connected: bool,
    state: String,
    integration_id: String,
    display_name: String,
    last_error: Option<String>,
}

#[derive(Serialize)]
struct Scene {
    name: String,
    uuid: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecentEvent {
    sequence: i64,
    event_type: String,
    source: String,
    occurred_at_unix_ms: i64,
    payload: Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SceneList {
    scenes: Vec<Scene>,
    current_program_scene_name: Option<String>,
}

fn app_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|error| format!("Could not resolve application data directory: {error}"))
}

fn load_or_create_host(app: &AppHandle) -> Result<RoktanHost, String> {
    let data_dir = app_data_dir(app)?;
    fs::create_dir_all(&data_dir)
        .map_err(|error| format!("Could not create application data directory: {error}"))?;
    let database_path = data_dir.join("roktan.sqlite3");
    let workspace_path = data_dir.join(WORKSPACE_FILE);
    let endpoint = std::env::var("ROKTAN_OBS_ENDPOINT")
        .unwrap_or_else(|_| "ws://127.0.0.1:4455".to_owned());
    let password = std::env::var("ROKTAN_OBS_PASSWORD").ok();
    let config = ObsAdapterConfig::new(endpoint, password, 33)
        .map_err(|error| error.to_string())?;

    if workspace_path.exists() {
        let workspace_id = fs::read_to_string(&workspace_path)
            .map_err(|error| format!("Could not read workspace identity: {error}"))?;
        let workspace_id = Id::parse(workspace_id.trim())
            .map_err(|error| format!("Stored workspace identity is invalid: {error}"))?;
        RoktanHost::open(database_path, workspace_id, config)
            .map_err(|error| error.to_string())
    } else {
        let (host, workspace) =
            RoktanHost::create_workspace(&database_path, "Personal workspace", config)
                .map_err(|error| error.to_string())?;
        write_workspace_id(&workspace_path, workspace.id())?;
        Ok(host)
    }
}

fn write_workspace_id(path: &Path, id: Id) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, id.to_string())
        .map_err(|error| format!("Could not persist workspace identity: {error}"))?;
    fs::rename(&temporary, path)
        .map_err(|error| format!("Could not finalize workspace identity: {error}"))
}

#[tauri::command]
fn get_obs_status(state: State<'_, DesktopState>) -> Result<ObsStatus, String> {
    let host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    let snapshot = host.obs_snapshot().map_err(|error| error.to_string())?;
    Ok(ObsStatus {
        connected: snapshot.state == IntegrationState::Ready,
        state: format!("{:?}", snapshot.state).to_ascii_lowercase(),
        integration_id: snapshot.descriptor.id().to_owned(),
        display_name: snapshot.descriptor.display_name().to_owned(),
        last_error: host.last_ingestion_error(),
    })
}

#[tauri::command]
fn connect_obs(state: State<'_, DesktopState>) -> Result<ObsStatus, String> {
    let mut host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    host.start().map_err(|error| error.to_string())?;
    let snapshot = host.obs_snapshot().map_err(|error| error.to_string())?;
    Ok(ObsStatus {
        connected: snapshot.state == IntegrationState::Ready,
        state: format!("{:?}", snapshot.state).to_ascii_lowercase(),
        integration_id: snapshot.descriptor.id().to_owned(),
        display_name: snapshot.descriptor.display_name().to_owned(),
        last_error: host.last_ingestion_error(),
    })
}

#[tauri::command]
fn disconnect_obs(state: State<'_, DesktopState>) -> Result<ObsStatus, String> {
    let mut host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    host.stop().map_err(|error| error.to_string())?;
    let snapshot = host.obs_snapshot().map_err(|error| error.to_string())?;
    Ok(ObsStatus {
        connected: false,
        state: format!("{:?}", snapshot.state).to_ascii_lowercase(),
        integration_id: snapshot.descriptor.id().to_owned(),
        display_name: snapshot.descriptor.display_name().to_owned(),
        last_error: host.last_ingestion_error(),
    })
}

#[tauri::command]
fn list_obs_scenes(state: State<'_, DesktopState>) -> Result<SceneList, String> {
    let host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    let output = host.list_scenes().map_err(|error| error.to_string())?;
    let scenes = output
        .get("scenes")
        .and_then(Value::as_array)
        .ok_or_else(|| "OBS returned an invalid scene list".to_owned())?
        .iter()
        .map(|scene| {
            Ok(Scene {
                name: scene
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "OBS returned a scene without a name".to_owned())?
                    .to_owned(),
                uuid: scene.get("uuid").and_then(Value::as_str).map(str::to_owned),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let current_program_scene_name = output
        .get("current_program_scene_name")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok(SceneList {
        scenes,
        current_program_scene_name,
    })
}

#[tauri::command]
fn list_recent_events(state: State<'_, DesktopState>) -> Result<Vec<RecentEvent>, String> {
    let host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    let entries = host.read_events_after(0, 50).map_err(|error| error.to_string())?;
    Ok(entries
        .into_iter()
        .rev()
        .map(|entry| {
            let event = entry.event();
            RecentEvent {
                sequence: entry.sequence(),
                event_type: event.event_type().to_owned(),
                source: event.source().to_owned(),
                occurred_at_unix_ms: event.occurred_at_unix_ms(),
                payload: event.payload().clone(),
            }
        })
        .collect())
}

#[tauri::command]
fn list_automation_runs(state: State<'_, DesktopState>) -> Result<Vec<roktan_application::AutomationRun>, String> {
    let host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    host.list_automation_runs(100).map_err(|error| error.to_string())
}

#[tauri::command]
fn list_automation_attempts(
    run_id: String,
    state: State<'_, DesktopState>,
) -> Result<Vec<roktan_application::AutomationRunAttempt>, String> {
    let run_id = Id::parse(&run_id).map_err(|error| format!("Invalid automation run ID: {error}"))?;
    let host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    host.list_automation_attempts(run_id).map_err(|error| error.to_string())
}

#[tauri::command]
fn retry_automation_run(
    run_id: String,
    state: State<'_, DesktopState>,
) -> Result<roktan_application::AutomationRun, String> {
    let run_id = Id::parse(&run_id).map_err(|error| format!("Invalid automation run ID: {error}"))?;
    let host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    host.retry_automation_run(run_id).map_err(|error| error.to_string())
}

#[tauri::command]
fn list_automation_rules(state: State<'_, DesktopState>) -> Result<Vec<roktan_domain::AutomationRule>, String> {
    let host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    host.list_automation_rules().map_err(|error| error.to_string())
}

#[tauri::command]
fn create_automation_rule(
    name: String,
    event_type: String,
    action: AutomationAction,
    state: State<'_, DesktopState>,
) -> Result<roktan_domain::AutomationRule, String> {
    let host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    host.create_automation_rule(name, event_type, action)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_automation_enabled(
    rule_id: String,
    enabled: bool,
    state: State<'_, DesktopState>,
) -> Result<roktan_domain::AutomationRule, String> {
    let rule_id = Id::parse(&rule_id).map_err(|error| format!("Invalid automation rule ID: {error}"))?;
    let host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    host.set_automation_enabled(rule_id, enabled)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Automation rule was not found in this workspace".to_owned())
}

#[tauri::command]
fn switch_obs_scene(
    scene_name: String,
    state: State<'_, DesktopState>,
) -> Result<(), String> {
    let host = state.host.lock().map_err(|_| "Roktan host lock was poisoned")?;
    host.switch_scene(scene_name)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let host = load_or_create_host(app.handle())
                .map_err(std::io::Error::other)?;
            app.manage(DesktopState {
                host: Mutex::new(host),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_obs_status,
            connect_obs,
            disconnect_obs,
            list_obs_scenes,
            list_recent_events,
            list_automation_rules,
            list_automation_runs,
            list_automation_attempts,
            retry_automation_run,
            create_automation_rule,
            set_automation_enabled,
            switch_obs_scene
        ])
        .run(tauri::generate_context!())
        .expect("error while running Roktan");
}
