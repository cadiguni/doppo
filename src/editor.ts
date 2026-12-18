// Editor de Markdown do Doppo, em cima do CodeMirror 6.
//
// - realce de títulos, listas, ênfase, links e blocos de código (com a
//   linguagem do bloco, carregada sob demanda);
// - Enter continua listas, Tab / Shift+Tab recuam itens;
// - `- [ ]` vira uma caixinha clicável, e Ctrl+Enter marca/desmarca a tarefa
//   da linha do cursor;
// - Ctrl+F busca dentro da nota.

import { EditorState, Prec, RangeSetBuilder, Transaction, type Extension } from "@codemirror/state";
import {
  Decoration,
  EditorView,
  ViewPlugin,
  WidgetType,
  drawSelection,
  dropCursor,
  highlightSpecialChars,
  keymap,
  placeholder,
  rectangularSelection,
  type DecorationSet,
  type ViewUpdate,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { HighlightStyle, indentOnInput, syntaxHighlighting, syntaxTree, bracketMatching } from "@codemirror/language";
import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { languages } from "@codemirror/language-data";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { tags as t } from "@lezer/highlight";
import { toggleChange } from "./tasks";

const highlight = HighlightStyle.define([
  { tag: t.heading1, fontSize: "1.45em", fontWeight: "700" },
  { tag: t.heading2, fontSize: "1.25em", fontWeight: "700" },
  { tag: t.heading3, fontSize: "1.1em", fontWeight: "700" },
  { tag: [t.heading4, t.heading5, t.heading6], fontWeight: "700" },
  { tag: t.strong, fontWeight: "700" },
  { tag: t.emphasis, fontStyle: "italic" },
  { tag: t.strikethrough, textDecoration: "line-through" },
  { tag: t.link, color: "var(--accent)" },
  { tag: t.url, color: "var(--muted)" },
  { tag: t.monospace, fontFamily: "var(--mono)", color: "var(--code)" },
  { tag: t.quote, color: "var(--muted)", fontStyle: "italic" },
  { tag: [t.processingInstruction, t.contentSeparator], color: "var(--muted)" },
  // Cores dentro dos blocos de código
  { tag: [t.keyword, t.operatorKeyword, t.modifier], color: "var(--syn-keyword)" },
  { tag: [t.string, t.special(t.string), t.regexp], color: "var(--syn-string)" },
  { tag: [t.number, t.bool, t.null, t.atom], color: "var(--syn-number)" },
  { tag: [t.comment, t.lineComment, t.blockComment], color: "var(--muted)", fontStyle: "italic" },
  { tag: [t.function(t.variableName), t.function(t.propertyName)], color: "var(--syn-function)" },
  { tag: [t.typeName, t.className, t.namespace], color: "var(--syn-type)" },
  { tag: [t.meta, t.annotation], color: "var(--muted)" },
]);

/** Textos da busca (Ctrl+F) em português. */
const phrases = EditorState.phrases.of({
  Find: "Buscar",
  Replace: "Substituir",
  next: "próximo",
  previous: "anterior",
  all: "todos",
  "match case": "diferenciar maiúsculas",
  regexp: "regex",
  "by word": "palavra inteira",
  replace: "substituir",
  "replace all": "substituir todos",
  close: "fechar",
  "current match": "resultado atual",
  "on line": "na linha",
  "Go to line": "Ir para a linha",
  go: "ir",
});

// ---------- fundo dos blocos de código ----------

const codeLine = Decoration.line({ class: "cm-codeblock" });

function codeBlockDecorations(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  let last = -1;
  for (const { from, to } of view.visibleRanges) {
    syntaxTree(view.state).iterate({
      from,
      to,
      enter: (node) => {
        if (node.name !== "FencedCode" && node.name !== "CodeBlock") return;
        for (let pos = node.from; pos <= node.to; ) {
          const line = view.state.doc.lineAt(pos);
          if (line.from > last) {
            builder.add(line.from, line.from, codeLine);
            last = line.from;
          }
          pos = line.to + 1;
        }
        return false;
      },
    });
  }
  return builder.finish();
}

const codeBlocks = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = codeBlockDecorations(view);
    }
    update(u: ViewUpdate) {
      if (u.docChanged || u.viewportChanged || syntaxTree(u.startState) !== syntaxTree(u.state)) {
        this.decorations = codeBlockDecorations(u.view);
      }
    }
  },
  { decorations: (v) => v.decorations },
);

// ---------- caixinhas de tarefa ----------

/** A troca que marca/desmarca a tarefa da linha que começa em `lineFrom`, se houver. */
function taskChangeOnLine(state: EditorState, lineFrom: number) {
  const line = state.doc.lineAt(lineFrom);
  let change: ReturnType<typeof toggleChange> | null = null;
  syntaxTree(state).iterate({
    from: line.from,
    to: line.to,
    enter: (node) => {
      if (change || node.name !== "TaskMarker" || node.from < line.from) return;
      change = toggleChange({ from: node.from, checked: state.sliceDoc(node.from + 1, node.to - 1).toLowerCase() === "x" });
    },
  });
  return change;
}

class CheckboxWidget extends WidgetType {
  constructor(readonly checked: boolean) {
    super();
  }
  eq(other: CheckboxWidget) {
    return other.checked === this.checked;
  }
  toDOM() {
    const box = document.createElement("input");
    box.type = "checkbox";
    box.checked = this.checked;
    box.className = "cm-task-box";
    box.setAttribute("aria-label", this.checked ? "Tarefa feita" : "Tarefa a fazer");
    return box;
  }
  ignoreEvent() {
    return false;
  }
}

function taskDecorations(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  for (const { from, to } of view.visibleRanges) {
    syntaxTree(view.state).iterate({
      from,
      to,
      enter: (node) => {
        if (node.name !== "TaskMarker") return;
        const checked = view.state.sliceDoc(node.from + 1, node.to - 1).toLowerCase() === "x";
        builder.add(node.from, node.to, Decoration.replace({ widget: new CheckboxWidget(checked) }));
      },
    });
  }
  return builder.finish();
}

const taskCheckboxes = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = taskDecorations(view);
    }
    update(u: ViewUpdate) {
      if (u.docChanged || u.viewportChanged || syntaxTree(u.startState) !== syntaxTree(u.state)) {
        this.decorations = taskDecorations(u.view);
      }
    }
  },
  {
    decorations: (v) => v.decorations,
    eventHandlers: {
      mousedown(e, view) {
        const target = e.target as HTMLElement;
        if (!target.classList.contains("cm-task-box")) return false;
        const pos = view.posAtDOM(target);
        const change = taskChangeOnLine(view.state, pos);
        if (change) view.dispatch({ changes: change, userEvent: "input.task" });
        e.preventDefault();
        return true;
      },
    },
  },
);

/** Ctrl+Enter: marca/desmarca a tarefa da linha; numa linha comum, vira tarefa. */
function toggleTaskAtCursor(view: EditorView): boolean {
  const line = view.state.doc.lineAt(view.state.selection.main.head);
  const change = taskChangeOnLine(view.state, line.from);
  if (change) {
    view.dispatch({ changes: change, userEvent: "input.task" });
    return true;
  }
  // Linha de lista sem caixinha: adiciona uma. Linha solta: vira "- [ ] ".
  const m = /^(\s*(?:>\s*)*)((?:[-*+]|\d+[.)])\s+)?/.exec(line.text)!;
  const insertAt = line.from + m[0].length;
  const insert = m[2] ? "[ ] " : "- [ ] ";
  view.dispatch({
    changes: { from: insertAt, insert },
    selection: { anchor: view.state.selection.main.head + insert.length },
    userEvent: "input.task",
  });
  return true;
}

// ---------- API ----------

export interface NoteEditor {
  readonly view: EditorView;
  getValue(): string;
  /** Troca o texto inteiro. Com `keepCursor`, tenta manter a posição (útil ao recarregar de fora). */
  setValue(text: string, keepCursor?: boolean): void;
  focus(): void;
  cursorToEnd(): void;
  setHidden(hidden: boolean): void;
}

export function createEditor(parent: HTMLElement, onChange: () => void): NoteEditor {
  // Ctrl+/ fica para o guia rápido, e Ctrl+Enter para tarefas.
  const baseKeys = defaultKeymap.filter((k) => k.key !== "Mod-/" && k.key !== "Mod-Enter");
  let silent = false;

  const extensions: Extension[] = [
    highlightSpecialChars(),
    history(),
    drawSelection(),
    dropCursor(),
    rectangularSelection(),
    indentOnInput(),
    bracketMatching(),
    highlightSelectionMatches(),
    search({ top: true }),
    EditorState.allowMultipleSelections.of(true),
    EditorView.lineWrapping,
    EditorView.contentAttributes.of({ spellcheck: "false", autocapitalize: "sentences" }),
    placeholder("Escreva em Markdown..."),
    markdown({ base: markdownLanguage, codeLanguages: languages, addKeymap: true }),
    syntaxHighlighting(highlight),
    taskCheckboxes,
    codeBlocks,
    phrases,
    Prec.high(keymap.of([{ key: "Mod-Enter", run: toggleTaskAtCursor }])),
    keymap.of([...baseKeys, ...historyKeymap, ...searchKeymap, indentWithTab]),
    EditorView.updateListener.of((u) => {
      if (u.docChanged && !silent) onChange();
    }),
  ];

  const view = new EditorView({ parent, state: EditorState.create({ doc: "", extensions }) });

  return {
    view,
    getValue: () => view.state.doc.toString(),
    setValue(text, keepCursor = false) {
      if (!keepCursor) {
        // Outra nota: estado novo, com o histórico de desfazer limpo.
        view.setState(EditorState.create({ doc: text, extensions }));
        return;
      }
      // Mesma nota mudou por fora: troca o texto e mantém o cursor por perto.
      silent = true;
      try {
        view.dispatch({
          changes: { from: 0, to: view.state.doc.length, insert: text },
          selection: { anchor: Math.min(view.state.selection.main.head, text.length) },
          annotations: Transaction.addToHistory.of(false),
        });
      } finally {
        silent = false;
      }
    },
    focus: () => view.focus(),
    cursorToEnd() {
      view.dispatch({ selection: { anchor: view.state.doc.length }, scrollIntoView: true });
    },
    setHidden(hidden) {
      parent.hidden = hidden;
      if (!hidden) view.requestMeasure();
    },
  };
}
