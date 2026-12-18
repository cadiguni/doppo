// Listas de tarefas (`- [ ]` / `- [x]`) no texto Markdown.
//
// Usa o mesmo parser do editor (GFM), então `[ ]` dentro de blocos de código
// ou no meio de uma frase não conta como tarefa.

import { markdownLanguage } from "@codemirror/lang-markdown";

export interface TaskMarker {
  /** Posição do `[` no texto. */
  from: number;
  checked: boolean;
}

/** Todas as caixinhas de tarefa, na ordem em que aparecem (a mesma da prévia). */
export function findTasks(text: string): TaskMarker[] {
  const out: TaskMarker[] = [];
  markdownLanguage.parser.parse(text).iterate({
    enter(node) {
      if (node.name === "TaskMarker") {
        out.push({ from: node.from, checked: text[node.from + 1].toLowerCase() === "x" });
      }
    },
  });
  return out;
}

/** A troca de caractere que marca/desmarca uma caixinha. */
export function toggleChange(task: TaskMarker) {
  return { from: task.from + 1, to: task.from + 2, insert: task.checked ? " " : "x" };
}

/** Marca/desmarca a `index`-ésima tarefa do texto. Retorna null se não existir. */
export function toggleTask(text: string, index: number): string | null {
  const task = findTasks(text)[index];
  if (!task) return null;
  const c = toggleChange(task);
  return text.slice(0, c.from) + c.insert + text.slice(c.to);
}
