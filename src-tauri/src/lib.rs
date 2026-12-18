//! Doppo: backend Tauri.
//!
//! As notas são arquivos Markdown dentro de uma pasta raiz (o "cofre").
//! Todos os comandos recebem caminhos relativos ao cofre, com `/` como
//! separador, e recusam qualquer caminho que tente sair dele.

mod vault;

use std::path::PathBuf;
use std::sync::Mutex;

use tauri::{Manager, State};
use vault::{Entry, NoteContent, Vault};

struct AppState {
    vault: Mutex<Vault>,
}

type CmdResult<T> = Result<T, String>;

fn with_vault<T>(state: &State<AppState>, f: impl FnOnce(&Vault) -> std::io::Result<T>) -> CmdResult<T> {
    let vault = state.vault.lock().map_err(|e| e.to_string())?;
    f(&vault).map_err(|e| e.to_string())
}

#[tauri::command]
fn vault_root(state: State<AppState>) -> CmdResult<String> {
    with_vault(&state, |v| Ok(v.root().to_string_lossy().into_owned()))
}

#[tauri::command]
fn list_tree(state: State<AppState>) -> CmdResult<Vec<Entry>> {
    with_vault(&state, |v| v.list_tree())
}

#[tauri::command]
fn read_note(state: State<AppState>, path: String) -> CmdResult<String> {
    with_vault(&state, |v| v.read_note(&path))
}

#[tauri::command]
fn write_note(state: State<AppState>, path: String, content: String) -> CmdResult<()> {
    with_vault(&state, |v| v.write_note(&path, &content))
}

#[tauri::command]
fn create_folder(state: State<AppState>, path: String) -> CmdResult<()> {
    with_vault(&state, |v| v.create_folder(&path))
}

#[tauri::command]
fn rename_entry(state: State<AppState>, from: String, to: String) -> CmdResult<()> {
    with_vault(&state, |v| v.rename(&from, &to))
}

#[tauri::command]
fn delete_entry(state: State<AppState>, path: String) -> CmdResult<()> {
    with_vault(&state, |v| v.delete(&path))
}

#[tauri::command]
fn all_notes(state: State<AppState>) -> CmdResult<Vec<NoteContent>> {
    with_vault(&state, |v| v.all_notes())
}

/// Pasta padrão do cofre:
/// - `DOPPO_VAULT`, se definida;
/// - no desktop, `~/Doppo`;
/// - no Android, a pasta de dados do app.
fn default_vault_dir(app: &tauri::App) -> PathBuf {
    if let Ok(dir) = std::env::var("DOPPO_VAULT") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    #[cfg(desktop)]
    if let Ok(home) = app.path().home_dir() {
        return home.join("Doppo");
    }
    app.path()
        .app_data_dir()
        .map(|d| d.join("vault"))
        .unwrap_or_else(|_| PathBuf::from("Doppo"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = default_vault_dir(app);
            let vault = Vault::open(dir)?;
            app.manage(AppState { vault: Mutex::new(vault) });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            vault_root,
            list_tree,
            read_note,
            write_note,
            create_folder,
            rename_entry,
            delete_entry,
            all_notes,
        ])
        .run(tauri::generate_context!())
        .expect("erro ao iniciar o Doppo");
}
