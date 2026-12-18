import { marked } from "marked";
import DOMPurify from "dompurify";
import { storage, type Entry, type NoteContent } from "./storage";
import { setupHelp } from "./help";
import { createEditor } from "./editor";
import { toggleTask } from "./tasks";
import { setupSync } from "./sync";
import { isAndroid, needsFilesAccess, onBackButton, onSharedText, requestFilesAccess, setupSwipe, suggestedVault } from "./android";

// ---------- elementos ----------

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const app = $("app");
const treeEl = $("tree");
const editorEl = $("editor");
const preview = $("preview");
const empty = $("empty");
const notePathEl = $("note-path");
const saveStatus = $("save-status");
const btnToggle = $<HTMLButtonElement>("btn-toggle");
const searchEl = $("search");
const searchInput = $<HTMLInputElement>("search-input");
const searchResults = $("search-results");
const menuEl = $("context-menu");
const btnVault = $<HTMLButtonElement>("btn-vault");

// ---------- estado ----------

let tree: Entry[] = [];
let currentPath: string | null = null;
/** Pasta onde "nova nota" / "nova pasta" vão criar ("" = raiz). */
let targetFolder = "";
let mode: "edit" | "preview" = "edit";
let dirty = false;
let saveTimer: number | undefined;
let lastSaved = "";
const expanded = new Set<string>(JSON.parse(localStorage.getItem("doppo:expanded") ?? "[]"));

// ---------- utilidades ----------

const dirname = (p: string) => (p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : "");
const basename = (p: string) => p.slice(p.lastIndexOf("/") + 1);
const join = (dir: string, name: string) => (dir ? `${dir}/${name}` : name);
const stripMd = (name: string) => name.replace(/\.md$/i, "");
const withMd = (name: string) => (/\.md$/i.test(name) ? name : `${name}.md`);
const cleanName = (name: string) => name.trim().replace(/[\\:*?"<>|]/g, "-").replace(/^\.+/, "");

function exists(path: string, list: Entry[] = tree): boolean {
  return list.some((e) => e.path === path || exists(path, e.children));
}

function uniquePath(path: string): string {
  if (!exists(path)) return path;
  const base = path.replace(/\.md$/i, "");
  for (let i = 2; ; i++) {
    const candidate = `${base} ${i}.md`;
    if (!exists(candidate)) return candidate;
  }
}

function saveExpanded() {
  localStorage.setItem("doppo:expanded", JSON.stringify([...expanded]));
}

function showError(err: unknown) {
  console.error(err);
  saveStatus.textContent = `Erro: ${err instanceof Error ? err.message : String(err)}`;
  saveStatus.classList.add("error");
}

// ---------- editor ----------

const editor = createEditor(editorEl, () => {
  dirty = true;
  saveStatus.classList.remove("error");
  saveStatus.textContent = "Editando…";
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(saveNow, 600);
});

// ---------- diálogos ----------

const dialog = $("dialog");
const dialogForm = $<HTMLFormElement>("dialog-form");
const dialogLabel = $("dialog-label");
const dialogInput = $<HTMLInputElement>("dialog-input");

/** Pergunta um texto. Retorna null se cancelado. Sem `value`, vira uma confirmação. */
function ask(label: string, value?: string): Promise<string | null> {
  return new Promise((resolve) => {
    dialogLabel.textContent = label;
    dialogInput.hidden = value === undefined;
    dialogInput.value = value ?? "";
    dialog.hidden = false;
    (value === undefined ? $("dialog-ok") : dialogInput).focus();
    dialogInput.select();

    const close = (result: string | null) => {
      dialog.hidden = true;
      dialogForm.onsubmit = null;
      $("dialog-cancel").onclick = null;
      dialog.onkeydown = null;
      resolve(result);
    };
    dialogForm.onsubmit = (e) => {
      e.preventDefault();
      close(dialogInput.value);
    };
    $("dialog-cancel").onclick = () => close(null);
    dialog.onkeydown = (e) => {
      if (e.key === "Escape") close(null);
    };
  });
}

// ---------- árvore ----------

async function refreshTree() {
  tree = await storage.listTree();
  renderTree();
}

function renderTree() {
  treeEl.replaceChildren(renderLevel(tree));
}

function renderLevel(entries: Entry[]): HTMLUListElement {
  const ul = document.createElement("ul");
  for (const entry of entries) {
    const li = document.createElement("li");
    const row = document.createElement("div");
    row.className = `row ${entry.kind}`;
    row.dataset.path = entry.path;
    row.draggable = true;

    if (entry.kind === "folder") {
      const open = expanded.has(entry.path);
      row.textContent = `${open ? "▾" : "▸"} ${entry.name}`;
      if (entry.path === targetFolder) row.classList.add("target");
      row.onclick = () => {
        if (open) expanded.delete(entry.path);
        else expanded.add(entry.path);
        targetFolder = entry.path;
        saveExpanded();
        renderTree();
      };
      li.append(row);
      if (open) li.append(renderLevel(entry.children));
    } else {
      row.textContent = stripMd(entry.name);
      if (entry.path === currentPath) row.classList.add("active");
      row.onclick = () => openNote(entry.path);
      li.append(row);
    }
    row.oncontextmenu = (e) => {
      e.preventDefault();
      showMenu(entry, e.clientX, e.clientY);
    };
    ul.append(li);
  }
  return ul;
}

// ---------- arrastar e soltar ----------

let dragPath: string | null = null;
let dropRow: HTMLElement | null = null;
let expandTimer: number | undefined;

/** Para onde vai o item solto: a pasta sob o mouse, a pasta da nota sob o mouse, ou a raiz. */
function dropDestination(e: DragEvent): { folder: string; row: HTMLElement | null } {
  const row = (e.target as HTMLElement).closest<HTMLElement>(".row");
  if (!row) return { folder: "", row: null };
  const path = row.dataset.path!;
  return row.classList.contains("folder") ? { folder: path, row } : { folder: dirname(path), row };
}

function canDrop(folder: string, from = dragPath) {
  return from !== null && folder !== dirname(from) && !isInside(folder, from);
}

function setDropRow(row: HTMLElement | null) {
  if (row === dropRow) return;
  dropRow?.classList.remove("drop");
  treeEl.classList.remove("drop");
  window.clearTimeout(expandTimer);
  dropRow = row;
  if (row) {
    row.classList.add("drop");
    // Segurar em cima de uma pasta fechada abre ela.
    const path = row.dataset.path!;
    if (row.classList.contains("folder") && !expanded.has(path)) {
      expandTimer = window.setTimeout(() => {
        expanded.add(path);
        saveExpanded();
        renderTree();
      }, 700);
    }
  }
}

treeEl.addEventListener("dragstart", (e) => {
  const row = (e.target as HTMLElement).closest<HTMLElement>(".row");
  if (!row || !e.dataTransfer) return;
  dragPath = row.dataset.path!;
  e.dataTransfer.effectAllowed = "move";
  e.dataTransfer.setData("text/plain", dragPath);
  hideMenu();
});
treeEl.addEventListener("dragover", (e) => {
  const { folder, row } = dropDestination(e);
  if (!canDrop(folder)) {
    setDropRow(null);
    return;
  }
  e.preventDefault();
  if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
  setDropRow(row && row.classList.contains("folder") ? row : null);
  if (!folder) treeEl.classList.add("drop");
});
treeEl.addEventListener("dragleave", (e) => {
  if (!treeEl.contains(e.relatedTarget as Node)) setDropRow(null);
});
treeEl.addEventListener("dragend", () => {
  dragPath = null;
  setDropRow(null);
});
treeEl.addEventListener("drop", async (e) => {
  e.preventDefault();
  const { folder } = dropDestination(e);
  const from = dragPath;
  dragPath = null;
  setDropRow(null);
  if (!from || !canDrop(folder, from)) return;
  const to = join(folder, basename(from));
  if (exists(to)) {
    showError(`já existe "${basename(from)}" em ${folder || "Notas"}`);
    return;
  }
  if (folder) expanded.add(folder);
  await moveEntry(from, to);
});

function showMenu(entry: Entry, x: number, y: number) {
  const items: [string, () => void][] = [
    ["Renomear / mover", () => renameEntry(entry)],
    ["Apagar", () => deleteEntry(entry)],
  ];
  if (entry.kind === "folder") {
    items.unshift(
      ["Nota nova aqui", () => ((targetFolder = entry.path), newNote())],
      ["Pasta nova aqui", () => ((targetFolder = entry.path), newFolder())],
    );
  }
  menuEl.replaceChildren(
    ...items.map(([label, action]) => {
      const li = document.createElement("li");
      li.textContent = label;
      li.onclick = () => {
        hideMenu();
        action();
      };
      return li;
    }),
  );
  menuEl.style.left = `${Math.min(x, window.innerWidth - 180)}px`;
  menuEl.style.top = `${Math.min(y, window.innerHeight - 160)}px`;
  menuEl.hidden = false;
}

function hideMenu() {
  menuEl.hidden = true;
}

function expandTo(path: string) {
  let dir = dirname(path);
  while (dir) {
    expanded.add(dir);
    dir = dirname(dir);
  }
  saveExpanded();
}

// ---------- notas ----------

async function openNote(path: string) {
  try {
    await saveNow();
    const content = await storage.readNote(path);
    currentPath = path;
    targetFolder = dirname(path);
    editor.setValue(content);
    lastSaved = content;
    dirty = false;
    notePathEl.textContent = stripMd(path);
    saveStatus.textContent = "";
    btnToggle.disabled = false;
    empty.hidden = true;
    setMode(mode);
    expandTo(path);
    renderTree();
    app.classList.remove("show-sidebar");
    localStorage.setItem("doppo:last", path);
  } catch (err) {
    showError(err);
  }
}

function setMode(next: "edit" | "preview") {
  mode = next;
  if (!currentPath) return;
  editor.setHidden(mode !== "edit");
  preview.hidden = mode !== "preview";
  btnToggle.textContent = mode === "edit" ? "Prévia" : "Editar";
  if (mode === "preview") {
    renderPreview();
  } else {
    editor.focus();
  }
}

function renderPreview() {
  const scroll = preview.scrollTop;
  preview.innerHTML = DOMPurify.sanitize(marked.parse(editor.getValue(), { async: false }));
  // As caixinhas de tarefa vêm desabilitadas do marked; aqui elas funcionam.
  preview.querySelectorAll<HTMLInputElement>('input[type="checkbox"]').forEach((box, i) => {
    box.disabled = false;
    box.dataset.task = String(i);
  });
  preview.scrollTop = scroll;
}

// Clicar numa caixinha da prévia muda `- [ ]` para `- [x]` no arquivo (e vice-versa).
preview.addEventListener("click", (e) => {
  const box = e.target as HTMLElement;
  if (!(box instanceof HTMLInputElement) || box.dataset.task === undefined) return;
  const next = toggleTask(editor.getValue(), Number(box.dataset.task));
  if (next === null) return;
  editor.setValue(next, true);
  dirty = true;
  renderPreview();
  saveNow();
});

async function saveNow() {
  window.clearTimeout(saveTimer);
  if (!currentPath || !dirty) return;
  const path = currentPath;
  const content = editor.getValue();
  try {
    await storage.writeNote(path, content);
    if (path === currentPath) lastSaved = content;
    if (path === currentPath && content === editor.getValue()) dirty = false;
    saveStatus.classList.remove("error");
    saveStatus.textContent = "Salvo";
  } catch (err) {
    showError(err);
  }
}

async function newNote() {
  const name = await ask(`Nome da nota${targetFolder ? ` em ${targetFolder}` : ""}:`, "");
  if (name === null) return;
  const clean = cleanName(name) || new Date().toISOString().slice(0, 16).replace("T", " ").replace(":", "h");
  const path = uniquePath(join(targetFolder, withMd(clean)));
  try {
    await storage.writeNote(path, `# ${stripMd(basename(path))}\n\n`);
    await refreshTree();
    mode = "edit";
    await openNote(path);
    editor.cursorToEnd();
  } catch (err) {
    showError(err);
  }
}

async function newFolder() {
  const name = await ask(`Nome da pasta${targetFolder ? ` em ${targetFolder}` : ""}:`, "");
  if (!name || !cleanName(name)) return;
  const path = join(targetFolder, cleanName(name));
  try {
    await storage.createFolder(path);
    expanded.add(path);
    expandTo(path);
    targetFolder = path;
    await refreshTree();
  } catch (err) {
    showError(err);
  }
}

async function renameEntry(entry: Entry) {
  const shown = entry.kind === "note" ? stripMd(entry.path) : entry.path;
  const answer = await ask("Novo nome (use / para mover entre pastas):", shown);
  if (!answer) return;
  const parts = answer.split("/").map(cleanName).filter(Boolean);
  if (!parts.length) return;
  let to = parts.join("/");
  if (entry.kind === "note") to = withMd(to);
  await moveEntry(entry.path, to);
}

const isInside = (path: string, folder: string) => path === folder || path.startsWith(folder + "/");

/** Renomeia ou move, acompanhando a nota aberta e as pastas expandidas. */
async function moveEntry(from: string, to: string) {
  if (to === from) return;
  try {
    await saveNow();
    await storage.rename(from, to);
    const remap = (p: string) => (isInside(p, from) ? to + p.slice(from.length) : p);
    if (currentPath && isInside(currentPath, from)) {
      currentPath = remap(currentPath);
      notePathEl.textContent = stripMd(currentPath);
      localStorage.setItem("doppo:last", currentPath);
    }
    for (const p of [...expanded]) {
      if (isInside(p, from)) {
        expanded.delete(p);
        expanded.add(remap(p));
      }
    }
    if (isInside(targetFolder, from)) targetFolder = remap(targetFolder);
    expandTo(to);
    await refreshTree();
  } catch (err) {
    showError(err);
  }
}

function closeNote() {
  window.clearTimeout(saveTimer);
  currentPath = null;
  dirty = false;
  editor.setHidden(true);
  preview.hidden = true;
  empty.hidden = false;
  btnToggle.disabled = true;
  notePathEl.textContent = "Nenhuma nota aberta";
  saveStatus.textContent = "";
}

async function deleteEntry(entry: Entry) {
  const what = entry.kind === "folder" ? `a pasta "${entry.path}" e tudo dentro dela` : `a nota "${stripMd(entry.path)}"`;
  if ((await ask(`Apagar ${what}?`)) === null) return;
  try {
    await storage.remove(entry.path);
    if (currentPath && isInside(currentPath, entry.path)) closeNote();
    if (targetFolder === entry.path || targetFolder.startsWith(entry.path + "/")) targetFolder = "";
    await refreshTree();
  } catch (err) {
    showError(err);
  }
}

// ---------- mudanças feitas por fora (outro editor, git pull...) ----------

async function reloadFromDisk(paths: string[]) {
  try {
    await refreshTree();
    if (!currentPath) return;
    if (!exists(currentPath)) {
      // Apagada ou movida por fora. Se havia edição não salva, mantém na tela e grava de novo.
      if (dirty) saveNow();
      else closeNote();
      return;
    }
    if (paths.length && !paths.includes(currentPath)) return;
    const path = currentPath;
    const disk = await storage.readNote(path);
    if (path !== currentPath || disk === editor.getValue() || disk === lastSaved) return;
    if (dirty) {
      // Os dois mudaram: o que está na tela ganha no próximo salvamento, mas avisa.
      saveStatus.textContent = "A nota mudou fora do Doppo; a sua versão vai sobrescrever";
      saveStatus.classList.add("error");
      lastSaved = disk;
      return;
    }
    editor.setValue(disk, true);
    lastSaved = disk;
    if (mode === "preview") renderPreview();
    saveStatus.classList.remove("error");
    saveStatus.textContent = "Atualizada de fora";
  } catch (err) {
    showError(err);
  }
}

storage.onExternalChange(reloadFromDisk);

// ---------- sincronização (Git) ----------

setupSync({
  beforeSync: saveNow,
  afterSync: () => reloadFromDisk([]),
});

// ---------- pasta do cofre ----------

async function showVaultLocation() {
  const where = await storage.location();
  const label = $("vault-location");
  label.textContent = `Notas em: ${where}`;
  label.title = where;
}

btnVault.onclick = async () => {
  try {
    await saveNow();
    const root = isAndroid() ? await chooseVaultAndroid() : await storage.chooseVault();
    if (root === null) return;
    closeNote();
    expanded.clear();
    saveExpanded();
    localStorage.removeItem("doppo:last");
    targetFolder = "";
    await showVaultLocation();
    await refreshTree();
  } catch (err) {
    showError(err);
  }
};

/** No Android não há seletor de pastas: digita o caminho (com uma sugestão pronta). */
async function chooseVaultAndroid(): Promise<string | null> {
  const path = await ask(
    "Pasta das notas. A sugestão fica em Documents, visível para outros apps (gerenciador de arquivos, Obsidian). Deixe vazio para voltar à pasta interna do app.",
    suggestedVault(),
  );
  if (path === null) return null;
  if (needsFilesAccess(path.trim())) {
    requestFilesAccess();
    await ask('Permita "Acesso a todos os arquivos" para o Doppo na tela que abriu, volte e toque em "Trocar pasta" de novo.');
    return null;
  }
  return storage.useVault(path.trim());
}

// ---------- nota rápida ----------

/** Nota nova em "Rápidas/", com data e hora no nome, sem perguntar nada. */
async function quickNote() {
  try {
    await saveNow();
    const now = new Date();
    const pad = (n: number) => String(n).padStart(2, "0");
    const day = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
    const time = `${pad(now.getHours())}h${pad(now.getMinutes())}`;
    await refreshTree();
    const path = uniquePath(`Rápidas/${day} ${time}.md`);
    await storage.writeNote(path, `# Nota rápida ${pad(now.getDate())}/${pad(now.getMonth() + 1)} ${time}\n\n`);
    await refreshTree();
    mode = "edit";
    await openNote(path);
    editor.cursorToEnd();
  } catch (err) {
    showError(err);
  }
}

storage.onQuickNote(quickNote);

// ---------- compartilhar (Android) ----------

/** Texto compartilhado de outro app vira uma nota em "Compartilhadas/". */
onSharedText(async ({ title, text }) => {
  try {
    await saveNow();
    const firstLine = text.split("\n").find((l) => l.trim()) ?? "";
    const name =
      cleanName((title || firstLine).replace(/^#+\s*/, "").replace(/[/]/g, "-").slice(0, 60)) ||
      new Date().toISOString().slice(0, 16).replace("T", " ").replace(":", "h");
    await refreshTree();
    const path = uniquePath(`Compartilhadas/${withMd(name)}`);
    await storage.writeNote(path, title ? `# ${title}\n\n${text}\n` : `${text}\n`);
    await refreshTree();
    mode = "edit";
    await openNote(path);
    editor.cursorToEnd();
  } catch (err) {
    showError(err);
  }
});

// ---------- busca ----------

let searchCache: NoteContent[] = [];
let searchSelected = 0;

async function openSearch() {
  await saveNow();
  searchCache = await storage.allNotes();
  searchEl.hidden = false;
  searchInput.value = "";
  searchInput.focus();
  runSearch();
}

function closeSearch() {
  searchEl.hidden = true;
}

function normalize(s: string) {
  return s.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
}

function runSearch() {
  const terms = normalize(searchInput.value).split(/\s+/).filter(Boolean);
  const scored = searchCache
    .map((note) => {
      const title = normalize(note.path);
      const body = normalize(note.content);
      let score = 0;
      for (const t of terms) {
        if (title.includes(t)) score += 10;
        else if (body.includes(t)) score += 1;
        else return null;
      }
      let snippet = "";
      if (terms.length) {
        const i = body.indexOf(terms[0]);
        if (i >= 0) snippet = note.content.slice(Math.max(0, i - 30), i + 70).replace(/\s+/g, " ");
      }
      return { note, score, snippet };
    })
    .filter((r) => r !== null)
    .sort((a, b) => b.score - a.score || a.note.path.localeCompare(b.note.path))
    .slice(0, 50);

  searchSelected = 0;
  searchResults.replaceChildren(
    ...scored.map((r, i) => {
      const li = document.createElement("li");
      if (i === 0) li.classList.add("selected");
      const title = document.createElement("div");
      title.textContent = stripMd(r.note.path);
      li.append(title);
      if (r.snippet) {
        const snip = document.createElement("div");
        snip.className = "muted snippet";
        snip.textContent = r.snippet;
        li.append(snip);
      }
      li.onclick = () => {
        closeSearch();
        openNote(r.note.path);
      };
      li.dataset.path = r.note.path;
      return li;
    }),
  );
}

searchInput.addEventListener("input", runSearch);
searchInput.addEventListener("keydown", (e) => {
  const items = [...searchResults.children] as HTMLElement[];
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    if (!items.length) return;
    items[searchSelected]?.classList.remove("selected");
    searchSelected = (searchSelected + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
    items[searchSelected].classList.add("selected");
    items[searchSelected].scrollIntoView({ block: "nearest" });
  } else if (e.key === "Enter") {
    const path = items[searchSelected]?.dataset.path;
    if (path) {
      closeSearch();
      openNote(path);
    }
  } else if (e.key === "Escape") {
    closeSearch();
  }
});
searchEl.addEventListener("click", (e) => {
  if (e.target === searchEl) closeSearch();
});

// ---------- atalhos e botões ----------

$("btn-new-note").onclick = () => newNote();
$("btn-new-folder").onclick = () => newFolder();
$("btn-search").onclick = () => openSearch();
const help = setupHelp($("help"), $("help-body"), $("help-close"));
$("btn-help").onclick = () => help.open();
$("btn-menu").onclick = () => app.classList.toggle("show-sidebar");
setupSwipe(app);

// "Voltar" do Android: fecha o que estiver por cima; numa nota, volta para a lista.
onBackButton(() => {
  if (!menuEl.hidden) {
    hideMenu();
    return true;
  }
  for (const id of ["help", "sync-dialog", "search", "dialog"]) {
    const el = $(id);
    if (!el.hidden) {
      // Os diálogos já fecham com Esc; reaproveita isso.
      el.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      if (el.hidden) return true;
      el.hidden = true;
      return true;
    }
  }
  if (app.classList.contains("show-sidebar")) {
    app.classList.remove("show-sidebar");
    return true;
  }
  if (currentPath && window.matchMedia("(max-width: 720px)").matches) {
    saveNow();
    app.classList.add("show-sidebar");
    return true;
  }
  return false;
});
btnToggle.onclick = () => setMode(mode === "edit" ? "preview" : "edit");

// Clicar no vazio da árvore volta o alvo para a raiz.
treeEl.addEventListener("click", (e) => {
  if (e.target === treeEl) {
    targetFolder = "";
    renderTree();
  }
});
document.addEventListener("click", (e) => {
  if (!menuEl.contains(e.target as Node)) hideMenu();
});

document.addEventListener("keydown", (e) => {
  if (e.key === "F1") {
    e.preventDefault();
    help.toggle();
    return;
  }
  if (!(e.ctrlKey || e.metaKey)) {
    if (e.key === "Escape") hideMenu();
    return;
  }
  const key = e.key.toLowerCase();
  if (key === "n" && e.shiftKey) {
    e.preventDefault();
    quickNote();
  } else if (key === "n") {
    e.preventDefault();
    newNote();
  } else if (key === "p" || key === "k") {
    e.preventDefault();
    openSearch();
  } else if (key === "e" && currentPath) {
    e.preventDefault();
    setMode(mode === "edit" ? "preview" : "edit");
  } else if (key === "/") {
    e.preventDefault();
    help.toggle();
  } else if (key === "s") {
    e.preventDefault();
    saveNow();
  }
});

window.addEventListener("beforeunload", () => {
  saveNow();
});

// ---------- início ----------

(async () => {
  try {
    await showVaultLocation();
    btnVault.hidden = !(await storage.canChooseVault());
    await refreshTree();
    const last = localStorage.getItem("doppo:last");
    if (last && exists(last)) await openNote(last);
  } catch (err) {
    showError(err);
  }
})();
