# Doppo

App pessoal de notas, rápido e offline. O nome vem de Doppo Kunikida, que anota tudo no caderno dele.

- **Notas são arquivos Markdown** (`.md`) numa pasta comum, com pastas e subpastas. Nada de banco de dados nem formato fechado: dá para abrir com qualquer editor, ler com IA e versionar com Git.
- **Offline-first, sem login.** Abre e funciona, como um bloco de notas.
- **Sync via Git privado** (planejado): a pasta de notas é um repositório, e o app faz pull/push.
- **Um código, três lugares:** Linux (desktop), Android e navegador.

## Por que Tauri 2 + TypeScript

| | Tauri 2 + TS | Flutter + Dart |
|---|---|---|
| Linux, Android, navegador | Sim (navegador roda a mesma interface) | Sim |
| Linguagem | TypeScript (você já usa JS) + um pouco de Rust no backend | Dart (linguagem nova) |
| Tamanho do app | Pequeno (~5–10 MB, usa o WebView do sistema) | Maior (~20 MB+) |
| Editor Markdown | Ecossistema web enorme (CodeMirror, marked, etc.) | Menos opções maduras |
| Web | A mesma UI roda direto no navegador | Flutter Web funciona, mas é mais pesado |

O backend em Rust é pequeno (ler/gravar arquivos, depois git); quase todo o trabalho fica no TypeScript.

## Estrutura

```
index.html, src/        Interface (TypeScript + Vite)
  main.ts               Árvore de pastas, editor, prévia, busca, atalhos
  storage.ts            Camada de armazenamento: Tauri (arquivos) ou navegador (localStorage)
src-tauri/              Backend Tauri (Rust)
  src/vault.rs          Leitura/gravação das notas no disco (com testes)
  src/lib.rs            Comandos expostos à interface
docs/ROADMAP.md         O que vem depois
Dockerfile              Ambiente de build reproduzível (gera .deb/.rpm/AppImage)
```

## Onde ficam as notas

- **Linux:** `~/Doppo` (criada na primeira execução, com uma nota de boas-vindas).
- Para usar outra pasta: `DOPPO_VAULT=/caminho/das/notas doppo`.
- **Android:** pasta de dados do app (escolha de pasta vem no roadmap).
- **Navegador (`npm run dev`):** localStorage, só para testar a interface.

Arquivos e pastas que começam com `.` (como `.git`) ficam ocultos no app.

## Atalhos

| Atalho | Ação |
|---|---|
| `Ctrl+N` | Nota nova (na pasta selecionada) |
| `Ctrl+P` ou `Ctrl+K` | Buscar por título e conteúdo |
| `Ctrl+E` | Alternar editor / prévia |
| `Ctrl+S` | Salvar (também salva sozinho ao parar de digitar) |
| Botão direito na árvore | Renomear / mover, apagar, criar dentro da pasta |

Para mover uma nota, renomeie usando `/`: `Linux/Docker` move a nota para a pasta `Linux`.

## Rodando

### Pré-requisitos (Linux)

- Node.js 20+ e npm
- Rust (via [rustup](https://rustup.rs))
- Bibliotecas do sistema (Debian/Ubuntu):

```sh
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

Outras distros: veja <https://v2.tauri.app/start/prerequisites/>.

### Comandos

```sh
npm install

npm run dev           # só a interface, no navegador (http://localhost:1420)
npm run tauri dev     # app desktop em modo desenvolvimento
npm run tauri build   # gera .deb, .rpm e AppImage em src-tauri/target/release/bundle/
npm test              # testes do backend (Rust)
```

### Com Docker (sem instalar nada além do Docker)

O Doppo é um app desktop/celular, então ele **não roda** dentro de um container. O `Dockerfile` é um ambiente de build reproduzível: compila e testa sem instalar Rust, Node e as bibliotecas do WebKit na sua máquina.

```sh
docker build --target export --output dist-linux .   # gera .deb, .rpm e AppImage em ./dist-linux
docker build --target test .                         # roda o build da interface e os testes

# Shell de desenvolvimento com tudo instalado
docker build --target dev -t doppo-dev .
docker run --rm -it -v "$PWD":/app doppo-dev
```

Para gerar só alguns formatos: `--build-arg BUNDLES=deb`.

Depois é só instalar: `sudo apt install ./dist-linux/Doppo_0.1.0_amd64.deb` e abrir "Doppo" no menu.

### Android

Precisa do Android Studio (SDK + NDK) e das variáveis `ANDROID_HOME` / `NDK_HOME`. Depois:

```sh
npm run tauri android init
npm run tauri android dev      # roda no celular/emulador
npm run tauri android build    # gera o APK
```

## Licença

Uso pessoal. Defina uma licença antes de publicar.
