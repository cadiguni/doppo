// Sincronização do cofre com Git (só no app; no navegador a barra fica escondida).

import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "./storage";
import { isAndroid } from "./android";

interface SyncReport {
  committed: boolean;
  received: number;
  pushed: boolean;
  hasRemote: boolean;
  conflicts: string[];
}

interface SyncStatus {
  gitAvailable: boolean;
  isRepo: boolean;
  remote: string | null;
  branch: string | null;
  /** "git" (o do sistema) ou "libgit2" (embutida, sem SSH: use https + token). */
  engine: "git" | "libgit2";
}

interface SyncConfig {
  remote: string;
  hasToken: boolean;
  /** Só na gravação: undefined mantém o token salvo, "" apaga. */
  token?: string;
  onOpen: boolean;
  onClose: boolean;
  intervalMinutes: number;
}

export interface SyncHooks {
  /** Grava a nota aberta antes de sincronizar. */
  beforeSync(): Promise<void>;
  /** Recarrega árvore e nota depois de receber mudanças. */
  afterSync(report: SyncReport): Promise<void>;
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const pad = (n: number) => String(n).padStart(2, "0");
/** "2026-12-18 21h30", no horário local: vai no commit e no nome das cópias de conflito. */
function stamp(d = new Date()) {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}h${pad(d.getMinutes())}`;
}
const clock = (d = new Date()) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export function setupSync(hooks: SyncHooks) {
  if (!isTauri) return { syncNow: async () => {} };

  const bar = $("sync-bar");
  const btn = $<HTMLButtonElement>("btn-sync");
  const status = $("sync-status");
  const dialog = $("sync-dialog");
  const form = $<HTMLFormElement>("sync-form");
  const remoteInput = $<HTMLInputElement>("sync-remote");
  const tokenInput = $<HTMLInputElement>("sync-token");
  const onOpenInput = $<HTMLInputElement>("sync-on-open");
  const onCloseInput = $<HTMLInputElement>("sync-on-close");
  const intervalInput = $<HTMLInputElement>("sync-interval");

  let config: SyncConfig | null = null;
  let running: Promise<boolean> | null = null;
  let timer: number | undefined;

  bar.hidden = false;

  const setStatus = (text: string, error = false, title = text) => {
    status.textContent = text;
    status.title = title;
    status.classList.toggle("error", error);
  };

  async function loadConfig() {
    config = await invoke<SyncConfig>("get_sync_config");
    window.clearInterval(timer);
    if (config.remote && config.intervalMinutes > 0) {
      timer = window.setInterval(() => syncNow(true), config.intervalMinutes * 60_000);
    }
    if (!config.remote && !status.textContent) setStatus("sem remoto configurado");
    return config;
  }

  /** Sincroniza. `quiet`: automático, não abre a configuração se faltar remoto. Retorna se deu certo. */
  function syncNow(quiet = false): Promise<boolean> {
    if (running) return running;
    if (!quiet && config && !config.remote) {
      openSettings();
      return Promise.resolve(false);
    }
    running = (async () => {
      btn.disabled = true;
      btn.classList.add("busy");
      setStatus("sincronizando…");
      try {
        await hooks.beforeSync();
        const r = await invoke<SyncReport>("sync_now", { stamp: stamp() });
        if (r.received || r.conflicts.length) await hooks.afterSync(r);
        if (r.conflicts.length) {
          setStatus(
            `${plural(r.conflicts.length, "conflito", "conflitos")}: veja "(conflito …)"`,
            true,
            `As duas versões foram mantidas. Cópias criadas:\n${r.conflicts.join("\n")}`,
          );
        } else if (!r.hasRemote) {
          setStatus(`✓ ${clock()} (só local)`, false, `Commit local às ${clock()}; configure um remoto em ⚙ para enviar`);
        } else {
          const got = r.received ? ` · ${plural(r.received, "recebido", "recebidos")}` : "";
          setStatus(
            `✓ ${clock()}${got}`,
            false,
            `Sincronizado às ${clock()}${r.received ? `; ${plural(r.received, "arquivo recebido", "arquivos recebidos")}` : ""}`,
          );
        }
        return true;
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        setStatus(`erro: ${msg}`, true, msg);
        return false;
      } finally {
        btn.disabled = false;
        btn.classList.remove("busy");
        running = null;
      }
    })();
    return running;
  }

  async function openSettings() {
    const [cfg, st] = await Promise.all([loadConfig(), invoke<SyncStatus>("sync_status")]);
    $("sync-git-missing").hidden = st.gitAvailable;
    remoteInput.value = cfg.remote;
    tokenInput.value = "";
    const embedded = st.engine === "libgit2";
    tokenInput.placeholder = cfg.hasToken
      ? "token salvo (deixe vazio para manter; digite - para apagar)"
      : embedded
        ? "obrigatório: cole o token aqui"
        : "vazio = usar SSH";
    remoteInput.placeholder = embedded
      ? "https://github.com/usuario/notas.git"
      : "git@github.com:usuario/notas.git  ou  https://github.com/usuario/notas.git";
    $("sync-token-ssh").hidden = embedded;
    $("sync-token-embedded").hidden = !embedded;
    onOpenInput.checked = cfg.onOpen;
    onCloseInput.checked = cfg.onClose;
    intervalInput.value = String(cfg.intervalMinutes);
    dialog.hidden = false;
    remoteInput.focus();
  }

  const closeSettings = () => {
    dialog.hidden = true;
  };

  form.onsubmit = async (e) => {
    e.preventDefault();
    const typed = tokenInput.value.trim();
    const next: SyncConfig = {
      remote: remoteInput.value.trim(),
      hasToken: false,
      token: typed === "-" ? "" : typed || undefined,
      onOpen: onOpenInput.checked,
      onClose: onCloseInput.checked,
      intervalMinutes: Math.max(0, Math.min(1440, Math.round(Number(intervalInput.value) || 0))),
    };
    try {
      await invoke("set_sync_config", { config: next });
      closeSettings();
      await loadConfig();
      await syncNow(true);
    } catch (err) {
      setStatus(`erro: ${err instanceof Error ? err.message : String(err)}`, true);
    }
  };
  $("sync-cancel").onclick = closeSettings;
  dialog.addEventListener("keydown", (e) => {
    if (e.key === "Escape") closeSettings();
  });
  dialog.addEventListener("click", (e) => {
    if (e.target === dialog) closeSettings();
  });

  btn.onclick = () => syncNow();
  $("btn-sync-settings").onclick = () => openSettings();

  document.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      e.stopPropagation();
      syncNow();
    }
  }, true);

  // No celular o app não "fecha": vai para o fundo. Sincroniza ao sair e ao voltar.
  if (isAndroid()) {
    let leftAt = 0;
    document.addEventListener("visibilitychange", async () => {
      if (!config?.remote) return;
      if (document.visibilityState === "hidden") {
        leftAt = Date.now();
        if (config.onClose) syncNow(true);
        else await hooks.beforeSync();
      } else if (config.onOpen && Date.now() - leftAt > 60_000) {
        syncNow(true);
      }
    });
  }

  // Ao fechar a janela: espera o sync (no máximo 20 s) e fecha.
  (async () => {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().onCloseRequested(async () => {
      if (!config?.remote || !config.onClose) {
        await hooks.beforeSync();
        return;
      }
      setStatus("sincronizando antes de fechar…");
      await Promise.race([syncNow(true), new Promise((r) => setTimeout(r, 20_000))]);
    });
  })().catch((err) => console.error(err));

  // Ao abrir.
  loadConfig()
    .then((cfg) => {
      if (cfg.remote && cfg.onOpen) syncNow(true);
    })
    .catch((err) => setStatus(`erro: ${err instanceof Error ? err.message : String(err)}`, true));

  return { syncNow };
}
