// Camada de armazenamento do Doppo.
//
// No app (Tauri) as notas são arquivos .md numa pasta do disco.
// No navegador puro (`npm run dev`) usamos o localStorage como cofre de
// demonstração, para testar a interface sem compilar o app.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type EntryKind = "folder" | "note";

export interface Entry {
  name: string;
  /** Caminho relativo ao cofre, com "/" */
  path: string;
  kind: EntryKind;
  children: Entry[];
}

export interface NoteContent {
  path: string;
  content: string;
}

export interface Storage {
  /** Onde as notas ficam, para mostrar ao usuário. */
  location(): Promise<string>;
  listTree(): Promise<Entry[]>;
  readNote(path: string): Promise<string>;
  writeNote(path: string, content: string): Promise<void>;
  createFolder(path: string): Promise<void>;
  rename(from: string, to: string): Promise<void>;
  remove(path: string): Promise<void>;
  allNotes(): Promise<NoteContent[]>;
  /** Se dá para trocar a pasta do cofre pela interface. */
  canChooseVault(): Promise<boolean>;
  /** Abre o seletor de pasta e troca o cofre. Retorna o novo local, ou null se cancelado. */
  chooseVault(): Promise<string | null>;
  /** Troca o cofre para um caminho digitado ("" = pasta padrão). Retorna o novo local. */
  useVault(path: string): Promise<string | null>;
  /** Avisa quando arquivos do cofre mudam por fora do app. */
  onExternalChange(cb: (paths: string[]) => void): void;
  /** Pedido de "nota rápida" (atalho global ou `doppo --nota-rapida`). */
  onQuickNote(cb: () => void): void;
}

class TauriStorage implements Storage {
  location() {
    return invoke<string>("vault_root");
  }
  listTree() {
    return invoke<Entry[]>("list_tree");
  }
  readNote(path: string) {
    return invoke<string>("read_note", { path });
  }
  writeNote(path: string, content: string) {
    return invoke<void>("write_note", { path, content });
  }
  createFolder(path: string) {
    return invoke<void>("create_folder", { path });
  }
  rename(from: string, to: string) {
    return invoke<void>("rename_entry", { from, to });
  }
  remove(path: string) {
    return invoke<void>("delete_entry", { path });
  }
  allNotes() {
    return invoke<NoteContent[]>("all_notes");
  }
  async canChooseVault() {
    return !(await invoke<boolean>("vault_from_env"));
  }
  async chooseVault() {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const dir = await open({ directory: true, title: "Escolha a pasta das notas", defaultPath: await this.location() });
    if (typeof dir !== "string") return null;
    return this.useVault(dir);
  }
  useVault(path: string) {
    return invoke<string>("choose_vault", { path });
  }
  onExternalChange(cb: (paths: string[]) => void) {
    listen<{ paths: string[] }>("vault-changed", (e) => cb(e.payload.paths));
  }
  onQuickNote(cb: () => void) {
    listen("quick-note", () => cb());
    // Aberto com `doppo --nota-rapida`
    invoke<string | null>("take_startup_action").then((action) => {
      if (action === "quick-note") cb();
    });
  }
}

/** Cofre de demonstração no localStorage (só para o modo navegador). */
class BrowserStorage implements Storage {
  private key = "doppo:vault";

  private load(): { notes: Record<string, string>; folders: string[] } {
    const raw = localStorage.getItem(this.key);
    if (raw) return JSON.parse(raw);
    return {
      notes: {
        "Bem-vindo.md":
          "# Bem-vindo ao Doppo\n\nVocê está no **modo navegador**: as notas ficam no localStorage.\n\n- `Ctrl+N`: nota nova\n- `Ctrl+P`: buscar\n- `Ctrl+E`: editor / prévia\n",
        "Linux/Comandos úteis.md": "# Comandos úteis\n\n```sh\nip a\nsudo ss -tulpn\n```\n\n- [ ] testar o Doppo\n- [x] criar o repo\n",
      },
      folders: ["Linux"],
    };
  }

  private save(data: { notes: Record<string, string>; folders: string[] }) {
    localStorage.setItem(this.key, JSON.stringify(data));
  }

  async location() {
    return "navegador (localStorage)";
  }

  async listTree() {
    const data = this.load();
    const root: Entry[] = [];
    const ensureFolder = (path: string): Entry[] => {
      if (!path) return root;
      const parts = path.split("/");
      let level = root;
      let acc = "";
      for (const part of parts) {
        acc = acc ? `${acc}/${part}` : part;
        let f = level.find((e) => e.kind === "folder" && e.name === part);
        if (!f) {
          f = { name: part, path: acc, kind: "folder", children: [] };
          level.push(f);
        }
        level = f.children;
      }
      return level;
    };
    data.folders.forEach(ensureFolder);
    for (const path of Object.keys(data.notes)) {
      const i = path.lastIndexOf("/");
      ensureFolder(i < 0 ? "" : path.slice(0, i)).push({
        name: path.slice(i + 1),
        path,
        kind: "note",
        children: [],
      });
    }
    const sort = (list: Entry[]) => {
      list.sort((a, b) =>
        a.kind !== b.kind ? (a.kind === "folder" ? -1 : 1) : a.name.localeCompare(b.name),
      );
      list.forEach((e) => sort(e.children));
    };
    sort(root);
    return root;
  }

  async readNote(path: string) {
    const content = this.load().notes[path];
    if (content === undefined) throw new Error(`nota não encontrada: ${path}`);
    return content;
  }

  async writeNote(path: string, content: string) {
    const data = this.load();
    data.notes[path] = content;
    this.save(data);
  }

  async createFolder(path: string) {
    const data = this.load();
    if (!data.folders.includes(path)) data.folders.push(path);
    this.save(data);
  }

  async rename(from: string, to: string) {
    const data = this.load();
    const move = (p: string) => (p === from || p.startsWith(from + "/") ? to + p.slice(from.length) : p);
    if (data.notes[to] !== undefined || data.folders.includes(to)) {
      throw new Error("já existe um item com esse nome");
    }
    data.notes = Object.fromEntries(Object.entries(data.notes).map(([p, c]) => [move(p), c]));
    data.folders = data.folders.map(move);
    this.save(data);
  }

  async remove(path: string) {
    const data = this.load();
    const inside = (p: string) => p === path || p.startsWith(path + "/");
    data.notes = Object.fromEntries(Object.entries(data.notes).filter(([p]) => !inside(p)));
    data.folders = data.folders.filter((p) => !inside(p));
    this.save(data);
  }

  async allNotes() {
    return Object.entries(this.load().notes).map(([path, content]) => ({ path, content }));
  }

  async canChooseVault() {
    return false;
  }
  async chooseVault() {
    return null;
  }
  async useVault() {
    return null;
  }
  onExternalChange(cb: (paths: string[]) => void) {
    // Outra aba do navegador mexeu no cofre de demonstração.
    window.addEventListener("storage", (e) => {
      if (e.key === this.key) cb([]);
    });
  }
  onQuickNote() {}
}

export const isTauri = "__TAURI_INTERNALS__" in window;

export const storage: Storage = isTauri ? new TauriStorage() : new BrowserStorage();
