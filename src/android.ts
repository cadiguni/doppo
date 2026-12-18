// Recursos que só existem no app Android.
//
// O lado Kotlin (MainActivity.kt) expõe `window.DoppoAndroid`. No desktop e no
// navegador esse objeto não existe e tudo aqui vira "não faz nada".

interface AndroidBridge {
  takeSharedText(): string | null;
  hasAllFilesAccess(): boolean;
  requestAllFilesAccess(): void;
  documentsDir(): string;
}

declare global {
  interface Window {
    DoppoAndroid?: AndroidBridge;
    /** Chamado pelo botão "voltar" do Android. Retorna se fechou algo. */
    doppoBack?: () => boolean;
  }
}

/** Define o que o "voltar" do Android faz. */
export function onBackButton(handler: () => boolean) {
  window.doppoBack = handler;
}

const bridge = () => window.DoppoAndroid;

export const isAndroid = () => bridge() !== undefined;

export interface SharedText {
  title: string;
  text: string;
}

/** Chama `cb` quando outro app compartilha texto com o Doppo (inclusive o que abriu o app). */
export function onSharedText(cb: (shared: SharedText) => void) {
  const b = bridge();
  if (!b) return;
  const check = () => {
    const raw = b.takeSharedText();
    if (!raw) return;
    try {
      cb(JSON.parse(raw) as SharedText);
    } catch (err) {
      console.error(err);
    }
  };
  window.addEventListener("doppo-share", check);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") check();
  });
  check();
}

/** Pasta sugerida no armazenamento do celular, visível para outros apps. */
export const suggestedVault = () => {
  const b = bridge();
  return b ? `${b.documentsDir()}/Doppo` : "";
};

/** Pastas fora da área do app precisam de "acesso a todos os arquivos". */
export function needsFilesAccess(path: string) {
  const b = bridge();
  return !!b && path.startsWith("/storage/") && !b.hasAllFilesAccess();
}

export function requestFilesAccess() {
  bridge()?.requestAllFilesAccess();
}

/**
 * Deslizar o dedo a partir da borda esquerda abre a lista de notas;
 * deslizar para a esquerda fecha.
 */
export function setupSwipe(app: HTMLElement) {
  let startX = 0;
  let startY = 0;
  let tracking = false;
  const EDGE = 32;
  const MIN = 60;
  app.addEventListener(
    "touchstart",
    (e) => {
      if (e.touches.length !== 1) return;
      const t = e.touches[0];
      const open = app.classList.contains("show-sidebar");
      tracking = open || t.clientX <= EDGE;
      startX = t.clientX;
      startY = t.clientY;
    },
    { passive: true },
  );
  app.addEventListener(
    "touchend",
    (e) => {
      if (!tracking) return;
      tracking = false;
      const t = e.changedTouches[0];
      const dx = t.clientX - startX;
      const dy = t.clientY - startY;
      if (Math.abs(dx) < MIN || Math.abs(dy) > Math.abs(dx)) return;
      app.classList.toggle("show-sidebar", dx > 0);
    },
    { passive: true },
  );
}
