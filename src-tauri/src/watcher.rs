//! Observa a pasta do cofre e avisa a interface quando algo muda por fora
//! (outro editor, `git pull`, gerenciador de arquivos...).
//!
//! Os eventos chegam em rajadas, então juntamos tudo que acontece até a pasta
//! ficar ~300 ms quieta e mandamos um único evento `vault-changed` com a lista
//! de caminhos (relativos ao cofre) que mudaram. Ocultos são ignorados.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use notify::{EventKind, RecursiveMode, Watcher};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::vault::Vault;

const QUIET: Duration = Duration::from_millis(300);

#[derive(Clone, Serialize)]
struct VaultChanged {
    paths: Vec<String>,
}

/// Começa a observar o cofre. Soltar (drop) o valor retornado para tudo.
pub fn watch(app: AppHandle, root: PathBuf) -> notify::Result<notify::RecommendedWatcher> {
    let (tx, rx) = mpsc::channel::<notify::Result<notify::Event>>();
    let mut watcher = notify::recommended_watcher(tx)?;
    watcher.watch(&root, RecursiveMode::Recursive)?;

    std::thread::spawn(move || {
        // Só para calcular caminhos relativos; não toca em arquivos.
        let vault = Vault::at(root);
        // Quando o watcher é solto, o canal fecha e a thread termina.
        while let Ok(first) = rx.recv() {
            let mut changed = BTreeSet::new();
            let mut collect = |res: notify::Result<notify::Event>| {
                let Ok(event) = res else { return };
                if matches!(event.kind, EventKind::Access(_)) {
                    return;
                }
                for path in &event.paths {
                    if let Some(rel) = vault.visible_rel(path)
                        && !rel.ends_with(".tmp")
                    {
                        changed.insert(rel);
                    }
                }
            };
            collect(first);
            loop {
                match rx.recv_timeout(QUIET) {
                    Ok(res) => collect(res),
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
            if !changed.is_empty() {
                let _ = app.emit(
                    "vault-changed",
                    VaultChanged {
                        paths: changed.into_iter().collect(),
                    },
                );
            }
        }
    });

    Ok(watcher)
}
