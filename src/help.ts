import { marked } from "marked";
import DOMPurify from "dompurify";

/** Exemplos do guia rápido: [o que se escreve, explicação curta]. */
const MARKDOWN_EXAMPLES: [string, string][] = [
  ["# Título\n## Subtítulo\n### Seção", "Títulos: um # por nível (até 6)"],
  ["**negrito** e *itálico*", "Ênfase no meio do texto"],
  ["~~riscado~~", "Texto riscado"],
  ["`comando`", "Código ou comando dentro da frase"],
  ["```bash\nsudo apt update\nsudo apt upgrade\n```", "Bloco de código (o nome da linguagem é opcional)"],
  ["- item\n- outro item\n    - subitem", "Lista com marcadores (recue 4 espaços para subitens)"],
  ["1. primeiro\n2. segundo", "Lista numerada"],
  ["- [ ] a fazer\n- [x] feito", "Lista de tarefas"],
  ["[Doppo no GitHub](https://github.com/cadiguni/doppo)", "Link com texto"],
  ["> Uma citação ou observação", "Citação / destaque"],
  ["| Comando | Faz |\n| --- | --- |\n| ls | lista |\n| cd | entra |", "Tabela"],
  ["---", "Linha separadora"],
  ["Linha um  \nLinha dois", "Quebra de linha: dois espaços no fim (ou uma linha vazia para novo parágrafo)"],
];

const SHORTCUTS: [string, string][] = [
  ["Ctrl+N", "Nota nova"],
  ["Ctrl+Shift+N", "Nota rápida (na pasta Rápidas, sem perguntar o nome)"],
  ["Ctrl+Alt+N", "Nota rápida de qualquer lugar, com o Doppo aberto (X11; no Wayland veja o README)"],
  ["Ctrl+P", "Buscar notas"],
  ["Ctrl+F", "Buscar dentro da nota"],
  ["Ctrl+Enter", "Marcar / desmarcar a tarefa da linha (ou transformar a linha em tarefa)"],
  ["Tab ou Shift+Tab", "Recuar / desrecuar o item da lista"],
  ["Ctrl+E", "Alternar editor / prévia"],
  ["Ctrl+S", "Salvar agora (já salva sozinho)"],
  ["Ctrl+Shift+S", "Sincronizar com o Git (commit + pull + push)"],
  ["Ctrl+/ ou F1", "Abrir este guia"],
  ["Esc", "Fechar"],
];

const render = (md: string) => DOMPurify.sanitize(marked.parse(md, { async: false }));

function cell(tag: "td" | "th", content: string | Node, className?: string) {
  const el = document.createElement(tag);
  if (className) el.className = className;
  el.append(content);
  return el;
}

function buildHelp(body: HTMLElement) {
  const table = document.createElement("table");
  table.className = "help-table";
  const head = document.createElement("tr");
  head.append(cell("th", "Você escreve"), cell("th", "Fica assim"));
  table.append(head);
  for (const [source, note] of MARKDOWN_EXAMPLES) {
    const tr = document.createElement("tr");
    const pre = document.createElement("pre");
    pre.textContent = source;
    const result = document.createElement("div");
    result.className = "markdown help-result";
    result.innerHTML = render(source);
    const noteEl = document.createElement("div");
    noteEl.className = "muted help-note";
    noteEl.textContent = note;
    const left = cell("td", pre, "help-source");
    left.append(noteEl);
    tr.append(left, cell("td", result));
    table.append(tr);
  }

  const shortcuts = document.createElement("table");
  shortcuts.className = "help-table help-shortcuts";
  for (const [keys, what] of SHORTCUTS) {
    const tr = document.createElement("tr");
    const k = document.createElement("td");
    keys.split(" ou ").forEach((combo, i) => {
      if (i) k.append(" ou ");
      combo.split("+").forEach((part, j) => {
        if (j) k.append("+");
        const kbd = document.createElement("kbd");
        kbd.textContent = part;
        k.append(kbd);
      });
    });
    tr.append(k, cell("td", what));
    shortcuts.append(tr);
  }

  const h1 = document.createElement("h3");
  h1.textContent = "Markdown";
  const h2 = document.createElement("h3");
  h2.textContent = "Atalhos";
  body.replaceChildren(h1, table, h2, shortcuts);
}

export function setupHelp(overlay: HTMLElement, body: HTMLElement, closeBtn: HTMLElement) {
  let built = false;
  const close = () => (overlay.hidden = true);
  closeBtn.onclick = close;
  overlay.addEventListener("click", (e) => {
    if (e.target === overlay) close();
  });
  overlay.addEventListener("keydown", (e) => {
    if (e.key === "Escape") close();
  });
  return {
    open() {
      if (!built) {
        buildHelp(body);
        built = true;
      }
      overlay.hidden = false;
      closeBtn.focus();
    },
    close,
    toggle() {
      if (overlay.hidden) this.open();
      else close();
    },
  };
}
