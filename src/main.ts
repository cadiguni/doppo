import { marked } from "marked";
import DOMPurify from "dompurify";
import { storage, type Entry, type NoteContent } from "./storage";
import { setupHelp } from "./help";

// ---------- elementos ----------

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const app = $("app");
const treeEl = $("tree");
const editor = $<HTMLTextAreaElement>("editor");
const preview = $("preview");
const empty = $("empty");
const notePathEl = $("note-path");
const saveStatus = $("save-status");
const btnToggle = $<HTMLButtonElement>("btn-toggle");
const searchEl = $("search");
const searchInput = $<HTMLInputElement>("search-input");
const searchResults = $("search-results");
const menuEl = $("context-menu");

// ---------- estado ----------

let tree: Entry[] = [];
let currentPath: string | null = null;
/** Pasta onde "nova nota" / "nova pasta" vão criar ("" = raiz). */
let targetFolder = "";
let mode: "edit" | "preview" = "edit";
let dirty = false;
let saveTimer: number | undefined;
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
    editor.value = content;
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
  editor.hidden = mode !== "edit";
  preview.hidden = mode !== "preview";
  btnToggle.textContent = mode === "edit" ? "Prévia" : "Editar";
  if (mode === "preview") {
    preview.innerHTML = DOMPurify.sanitize(marked.parse(editor.value, { async: false }));
  } else {
    editor.focus();
  }
}

async function saveNow() {
  window.clearTimeout(saveTimer);
  if (!currentPath || !dirty) return;
  const path = currentPath;
  const content = editor.value;
  try {
    await storage.writeNote(path, content);
    if (path === currentPath && content === editor.value) dirty = false;
    saveStatus.classList.remove("error");
    saveStatus.textContent = "Salvo";
  } catch (err) {
    showError(err);
  }
}

editor.addEventListener("input", () => {
  dirty = true;
  saveStatus.classList.remove("error");
  saveStatus.textContent = "Editando…";
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(saveNow, 600);
});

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
    editor.setSelectionRange(editor.value.length, editor.value.length);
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
  if (to === entry.path) return;
  try {
    await saveNow();
    await storage.rename(entry.path, to);
    if (currentPath && (currentPath === entry.path || currentPath.startsWith(entry.path + "/"))) {
      currentPath = to + currentPath.slice(entry.path.length);
      notePathEl.textContent = stripMd(currentPath);
    }
    expandTo(to);
    await refreshTree();
  } catch (err) {
    showError(err);
  }
}

async function deleteEntry(entry: Entry) {
  const what = entry.kind === "folder" ? `a pasta "${entry.path}" e tudo dentro dela` : `a nota "${stripMd(entry.path)}"`;
  if ((await ask(`Apagar ${what}?`)) === null) return;
  try {
    await storage.remove(entry.path);
    if (currentPath && (currentPath === entry.path || currentPath.startsWith(entry.path + "/"))) {
      currentPath = null;
      dirty = false;
      editor.hidden = preview.hidden = true;
      empty.hidden = false;
      btnToggle.disabled = true;
      notePathEl.textContent = "Nenhuma nota aberta";
    }
    if (targetFolder === entry.path || targetFolder.startsWith(entry.path + "/")) targetFolder = "";
    await refreshTree();
  } catch (err) {
    showError(err);
  }
}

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
  if (key === "n") {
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
    $("vault-location").textContent = `Notas em: ${await storage.location()}`;
    await refreshTree();
    const last = localStorage.getItem("doppo:last");
    if (last && exists(last)) await openNote(last);
  } catch (err) {
    showError(err);
  }
})();
