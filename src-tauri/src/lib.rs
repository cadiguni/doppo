//! Doppo: backend Tauri.
//!
//! As notas são arquivos Markdown dentro de uma pasta raiz (o "cofre").
//! Todos os comandos recebem caminhos relativos ao cofre, com `/` como
//! separador, e recusam qualquer caminho que tente sair dele.

mod libgit;
mod sync;
mod vault;
mod watcher;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use vault::{Entry, NoteContent, Vault};

/// Argumento de linha de comando que abre o Doppo já numa nota rápida.
/// Útil para criar um atalho de teclado no GNOME/KDE (Wayland).
const QUICK_NOTE_ARG: &str = "--nota-rapida";

struct AppState {
    vault: Mutex<Vault>,
    /// Mantém o watcher vivo; trocar o valor para de observar a pasta antiga.
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
    /// Ação pedida na linha de comando, entregue à interface quando ela carrega.
    startup_action: Mutex<Option<String>>,
    /// Uma sincronização por vez: a segunda espera a primeira terminar.
    sync_lock: Arc<Mutex<()>>,
}

/// Preferências salvas em `~/.config/dev.cadiguni.doppo/config.json`.
#[derive(Default, Serialize, Deserialize)]
struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vault: Option<PathBuf>,
    #[serde(default)]
    sync: SyncSettings,
}

/// Preferências de sincronização. O endereço do remoto fica no próprio
/// repositório (`git remote`), não aqui.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct SyncSettings {
    /// Token para HTTPS (GitHub, GitLab...). Vazio = usa SSH / credenciais do git.
    #[serde(skip_serializing_if = "String::is_empty")]
    token: String,
    on_open: bool,
    on_close: bool,
    /// A cada quantos minutos sincronizar sozinho (0 = desligado).
    interval_minutes: u32,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            token: String::new(),
            on_open: true,
            on_close: true,
            interval_minutes: 0,
        }
    }
}

fn config_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("config.json"))
}

fn load_config(app: &AppHandle) -> Config {
    config_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_config(app: &AppHandle, config: &Config) -> std::io::Result<()> {
    let path = config_path(app)
        .ok_or_else(|| std::io::Error::other("pasta de configuração indisponível"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(config)?)?;
    // Pode conter o token do Git: só o dono lê.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn start_watcher(app: &AppHandle, state: &AppState, root: &Path) {
    // Primeiro solta o antigo, depois liga o novo.
    let mut slot = state.watcher.lock().unwrap_or_else(|e| e.into_inner());
    *slot = None;
    match watcher::watch(app.clone(), root.to_path_buf()) {
        Ok(w) => *slot = Some(w),
        // Sem watcher o app funciona igual, só não percebe mudanças externas.
        Err(e) => eprintln!("doppo: não deu para observar {}: {e}", root.display()),
    }
}

/// Traz a janela para a frente.
#[cfg(desktop)]
fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[cfg(desktop)]
fn quick_note(app: &AppHandle) {
    show_window(app);
    let _ = app.emit("quick-note", ());
}

type CmdResult<T> = Result<T, String>;

fn with_vault<T>(
    state: &State<AppState>,
    f: impl FnOnce(&Vault) -> std::io::Result<T>,
) -> CmdResult<T> {
    let vault = state.vault.lock().map_err(|e| e.to_string())?;
    f(&vault).map_err(|e| e.to_string())
}

#[tauri::command]
fn vault_root(state: State<AppState>) -> CmdResult<String> {
    with_vault(&state, |v| Ok(v.root().to_string_lossy().into_owned()))
}

/// Troca a pasta do cofre e lembra a escolha.
#[tauri::command]
/// Caminho vazio volta para a pasta padrão.
fn choose_vault(app: AppHandle, state: State<AppState>, path: String) -> CmdResult<String> {
    let mut config = load_config(&app);
    let path = path.trim();
    let dir = if path.is_empty() {
        config.vault = None;
        save_config(&app, &config).map_err(|e| e.to_string())?;
        default_vault_dir(&app)
    } else {
        PathBuf::from(path)
    };
    let vault = Vault::open(dir).map_err(|e| e.to_string())?;
    let root = vault.root().to_path_buf();
    config.vault = (!path.is_empty()).then(|| root.clone());
    save_config(&app, &config).map_err(|e| e.to_string())?;
    *state.vault.lock().map_err(|e| e.to_string())? = vault;
    start_watcher(&app, &state, &root);
    Ok(root.to_string_lossy().into_owned())
}

/// `DOPPO_VAULT` tem prioridade sobre a escolha feita na interface.
#[tauri::command]
fn vault_from_env() -> bool {
    std::env::var("DOPPO_VAULT").is_ok_and(|d| !d.is_empty())
}

#[tauri::command]
fn take_startup_action(state: State<AppState>) -> Option<String> {
    state.startup_action.lock().ok()?.take()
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

// ---------- sincronização (Git) ----------

/// O que a tela de sincronização mostra e edita.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncConfig {
    remote: String,
    /// Na leitura só diz se há token salvo; o valor não volta para a interface.
    has_token: bool,
    /// Na gravação: `None` mantém o token atual, `Some("")` apaga.
    #[serde(default, skip_serializing)]
    token: Option<String>,
    on_open: bool,
    on_close: bool,
    interval_minutes: u32,
}

/// Qual Git usar: o do sistema (SSH, credenciais de sempre) quando existe;
/// senão a libgit2 embutida (sempre, no Android).
enum Engine<'a> {
    System(sync::Git<'a>),
    Lib(libgit::LibGit<'a>),
}

fn system_git() -> bool {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    cfg!(not(target_os = "android")) && *INSTALLED.get_or_init(sync::git_installed)
}

impl<'a> Engine<'a> {
    fn new(dir: &'a Path, token: Option<&'a str>) -> Self {
        if system_git() {
            Engine::System(sync::Git::new(dir, token))
        } else {
            Engine::Lib(libgit::LibGit::new(dir, token))
        }
    }
    fn status(&self) -> sync::SyncStatus {
        match self {
            Engine::System(g) => g.status(),
            Engine::Lib(g) => g.status(),
        }
    }
    fn remote_url(&self) -> Option<String> {
        match self {
            Engine::System(g) => g.remote_url(),
            Engine::Lib(g) => g.remote_url(),
        }
    }
    fn set_remote(&self, url: &str) -> CmdResult<()> {
        match self {
            Engine::System(g) => g.set_remote(url),
            Engine::Lib(g) => g.set_remote(url),
        }
    }
    fn sync(&self, stamp: &str) -> CmdResult<sync::SyncReport> {
        match self {
            Engine::System(g) => g.sync(stamp),
            Engine::Lib(g) => g.sync(stamp),
        }
    }
}

fn vault_dir(state: &State<AppState>) -> CmdResult<PathBuf> {
    with_vault(state, |v| Ok(v.root().to_path_buf()))
}

#[tauri::command]
fn sync_status(state: State<AppState>) -> CmdResult<sync::SyncStatus> {
    let dir = vault_dir(&state)?;
    Ok(Engine::new(&dir, None).status())
}

#[tauri::command]
fn get_sync_config(app: AppHandle, state: State<AppState>) -> CmdResult<SyncConfig> {
    let dir = vault_dir(&state)?;
    let settings = load_config(&app).sync;
    Ok(SyncConfig {
        remote: Engine::new(&dir, None).remote_url().unwrap_or_default(),
        has_token: !settings.token.is_empty(),
        token: None,
        on_open: settings.on_open,
        on_close: settings.on_close,
        interval_minutes: settings.interval_minutes,
    })
}

#[tauri::command]
fn set_sync_config(app: AppHandle, state: State<AppState>, config: SyncConfig) -> CmdResult<()> {
    let dir = vault_dir(&state)?;
    Engine::new(&dir, None).set_remote(&config.remote)?;
    let mut saved = load_config(&app);
    if let Some(token) = config.token {
        saved.sync.token = token.trim().to_string();
    }
    saved.sync.on_open = config.on_open;
    saved.sync.on_close = config.on_close;
    saved.sync.interval_minutes = config.interval_minutes;
    save_config(&app, &saved).map_err(|e| e.to_string())
}

/// Commit + pull + push. Roda fora da thread principal para não travar a janela.
#[tauri::command]
async fn sync_now(
    app: AppHandle,
    state: State<'_, AppState>,
    stamp: String,
) -> CmdResult<sync::SyncReport> {
    let dir = vault_dir(&state)?;
    let token = load_config(&app).sync.token;
    let lock = state.sync_lock.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let token = (!token.is_empty()).then_some(token.as_str());
        Engine::new(&dir, token).sync(&stamp)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Pasta padrão do cofre:
/// - `DOPPO_VAULT`, se definida;
/// - a pasta escolhida na interface (config.json);
/// - no desktop, `~/Doppo`;
/// - no Android, a pasta de dados do app.
fn default_vault_dir(app: &AppHandle) -> PathBuf {
    if let Ok(dir) = std::env::var("DOPPO_VAULT")
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }
    if let Some(dir) = load_config(app).vault {
        return dir;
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

fn open_vault(app: &AppHandle) -> std::io::Result<Vault> {
    let dir = default_vault_dir(app);
    match Vault::open(dir.clone()) {
        Ok(v) => Ok(v),
        Err(e) => {
            // Pasta escolhida sumiu ou ficou sem permissão (ex.: pendrive): volta ao padrão.
            eprintln!("doppo: não deu para abrir {}: {e}", dir.display());
            let mut config = load_config(app);
            if config.vault.take().is_none() {
                return Err(e);
            }
            let _ = save_config(app, &config);
            Vault::open(default_vault_dir(app))
        }
    }
}

#[cfg(desktop)]
fn setup_global_shortcut(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    use tauri_plugin_global_shortcut::{
        Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
    };

    let quick = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyN);
    app.handle().plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(move |app, shortcut, event| {
                if shortcut == &quick && event.state() == ShortcutState::Pressed {
                    quick_note(app);
                }
            })
            .build(),
    )?;
    app.global_shortcut().register(quick)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();

    // Abrir o Doppo de novo (ex.: `doppo --nota-rapida` num atalho do sistema)
    // reaproveita a janela que já está aberta.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
        if argv.iter().any(|a| a == QUICK_NOTE_ARG) {
            quick_note(app);
        } else {
            show_window(app);
        }
    }));

    builder
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle().clone();
            #[cfg(target_os = "android")]
            if let Ok(dir) = handle.path().app_data_dir()
                && let Err(e) = libgit::setup_tls(&dir)
            {
                eprintln!("doppo: certificados para o sync indisponíveis: {e}");
            }
            let vault = open_vault(&handle)?;
            let root = vault.root().to_path_buf();
            let startup_action = std::env::args()
                .any(|a| a == QUICK_NOTE_ARG)
                .then(|| "quick-note".to_string());
            app.manage(AppState {
                vault: Mutex::new(vault),
                watcher: Mutex::new(None),
                startup_action: Mutex::new(startup_action),
                sync_lock: Arc::new(Mutex::new(())),
            });
            start_watcher(&handle, &app.state::<AppState>(), &root);

            // No Wayland o atalho global costuma não funcionar; aí vale o
            // atalho do sistema chamando `doppo --nota-rapida`.
            #[cfg(desktop)]
            if let Err(e) = setup_global_shortcut(app) {
                eprintln!("doppo: atalho global Ctrl+Alt+N indisponível: {e}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            vault_root,
            choose_vault,
            vault_from_env,
            take_startup_action,
            list_tree,
            read_note,
            write_note,
            create_folder,
            rename_entry,
            delete_entry,
            all_notes,
            sync_status,
            get_sync_config,
            set_sync_config,
            sync_now,
        ])
        .run(tauri::generate_context!())
        .expect("erro ao iniciar o Doppo");
}
