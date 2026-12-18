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
  main.ts               Árvore de pastas (com arrastar e soltar), prévia, busca, atalhos
  editor.ts             Editor CodeMirror 6 (realce de Markdown, caixinhas de tarefa)
  tasks.ts              Marcar / desmarcar `- [ ]` no texto
  storage.ts            Camada de armazenamento: Tauri (arquivos) ou navegador (localStorage)
src-tauri/              Backend Tauri (Rust)
  src/vault.rs          Leitura/gravação das notas no disco (com testes)
  src/lib.rs            Comandos expostos à interface, configuração, atalho global
  src/watcher.rs        Percebe mudanças feitas fora do app (outro editor, git pull)
docs/ROADMAP.md         O que vem depois
Dockerfile              Ambiente de build reproduzível (gera .deb/.rpm/AppImage)
```

## Onde ficam as notas

- **Linux:** `~/Doppo` (criada na primeira execução, com uma nota de boas-vindas).
- Para usar outra pasta: botão **Trocar pasta**, no rodapé da lateral. A escolha fica salva em `~/.config/dev.cadiguni.doppo/config.json`.
- A variável `DOPPO_VAULT=/caminho/das/notas doppo` tem prioridade sobre a escolha (aí o botão some).
- **Android:** pasta de dados do app (escolha de pasta vem no roadmap).
- **Navegador (`npm run dev`):** localStorage, só para testar a interface.

Arquivos e pastas que começam com `.` (como `.git`) ficam ocultos no app.

Se uma nota ou pasta mudar por fora (outro editor, gerenciador de arquivos, `git pull`), o Doppo atualiza a árvore e a nota aberta sozinho. Se você estiver editando a mesma nota naquele momento, a sua versão vale e o app avisa.

## Atalhos

| Atalho | Ação |
|---|---|
| `Ctrl+N` | Nota nova (na pasta selecionada) |
| `Ctrl+Shift+N` | Nota rápida: cria `Rápidas/AAAA-MM-DD HHhMM.md` sem perguntar o nome |
| `Ctrl+Alt+N` | Nota rápida **de qualquer lugar** (atalho global, com o Doppo aberto; veja abaixo) |
| `Ctrl+P` ou `Ctrl+K` | Buscar por título e conteúdo |
| `Ctrl+F` | Buscar dentro da nota |
| `Ctrl+Enter` | Marcar / desmarcar a tarefa da linha (numa linha comum, vira `- [ ]`) |
| `Tab` / `Shift+Tab` | Recuar / desrecuar item de lista |
| `Ctrl+E` | Alternar editor / prévia |
| `Ctrl+S` | Salvar (também salva sozinho ao parar de digitar) |
| Botão direito na árvore | Renomear / mover, apagar, criar dentro da pasta |

Para mover notas e pastas, **arraste** para outra pasta (ou para o espaço vazio da lateral, para ir para a raiz). Segurar em cima de uma pasta fechada abre ela. Também dá para renomear usando `/`: `Linux/Docker` move a nota para a pasta `Linux`.

As caixinhas de tarefa (`- [ ]`) são clicáveis no editor e na prévia, e o clique grava `- [x]` no arquivo.

### Nota rápida de qualquer lugar (atalho global)

- **X11 (e KDE/GNOME em sessão X11):** `Ctrl+Alt+N` funciona direto enquanto o Doppo estiver aberto (pode estar minimizado).
- **Wayland (padrão do Fedora com GNOME):** o Wayland não deixa apps capturarem teclas globais. Crie o atalho no sistema: *Configurações → Teclado → Atalhos de teclado → Ver e personalizar → Atalhos personalizados → +*, com o comando `doppo --nota-rapida` e a tecla que quiser (ex.: `Ctrl+Alt+N`). Se o Doppo já estiver aberto, ele reaproveita a mesma janela; se não, abre já na nota rápida.

## Rodando

### Pré-requisitos (Linux)

- Node.js 20+ e npm
- Rust (via [rustup](https://rustup.rs))
- Bibliotecas do sistema. Fedora:

```sh
sudo dnf install webkit2gtk4.1-devel openssl-devel curl wget file libappindicator-gtk3-devel \
  librsvg2-devel libxdo-devel
sudo dnf group install "c-development"
```

Debian/Ubuntu:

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

Depois é só instalar e abrir "Doppo" no menu:

```sh
sudo dnf install ./dist-linux/Doppo-0.2.0-1.x86_64.rpm   # Fedora
sudo apt install ./dist-linux/Doppo_0.2.0_amd64.deb      # Debian/Ubuntu
```

### Android

Precisa do Android Studio (SDK + NDK) e das variáveis `ANDROID_HOME` / `NDK_HOME`. Depois:

```sh
npm run tauri android init
npm run tauri android dev      # roda no celular/emulador
npm run tauri android build    # gera o APK
```

## Licença

Uso pessoal. Defina uma licença antes de publicar.
