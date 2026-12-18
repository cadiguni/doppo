# Roadmap do Doppo

Princípios que valem para tudo:

1. **As notas são do usuário.** Markdown puro em pastas. Se o Doppo sumir amanhã, as notas continuam legíveis.
2. **Offline primeiro.** Nada depende de internet; sync é um extra.
3. **Rápido.** Abrir o app e começar a escrever em menos de 1 segundo.
4. **Simples.** Sem login, sem conta, sem configuração obrigatória.

## v0.1 — Esqueleto

- [x] App Tauri 2 + TypeScript rodando no Linux e no navegador
- [x] Cofre em `~/Doppo` (ou `DOPPO_VAULT`), criado na primeira execução
- [x] Árvore de pastas e notas, criar / renomear / mover / apagar
- [x] Editor Markdown com prévia e salvamento automático
- [x] Busca por título e conteúdo (`Ctrl+P`), sem diferenciar acentos
- [x] Atalhos: nota nova, busca, editor/prévia, salvar
- [x] Layout que funciona no celular (lateral recolhível)
- [x] Testes do backend (leitura/gravação, caminhos fora do cofre recusados)
- [x] Dockerfile de build: gera .deb, .rpm e AppImage sem instalar nada além do Docker

## v0.2 — Uso diário

- [x] Editor melhor: CodeMirror 6 com realce de Markdown (títulos, listas, código, linguagem dos blocos)
- [x] Checkbox clicável na prévia e no editor (`- [ ]` vira `- [x]` no arquivo), `Ctrl+Enter` marca a linha
- [x] Escolher a pasta do cofre pela interface (e lembrar a escolha)
- [x] Arrastar e soltar notas e pastas entre pastas
- [x] Recarregar a árvore e a nota aberta quando arquivos mudam fora do app (watcher)
- [x] Atalho global `Ctrl+Alt+N` (X11) e `doppo --nota-rapida` para atalho do sistema (Wayland)
- [ ] Ícone e identidade visual próprios (fica para depois)

## v0.3 — Sync com Git

- [x] Inicializar o cofre como repositório Git
- [x] Botão "Sincronizar": commit automático + pull + push para um remoto privado (`Ctrl+Shift+S`)
- [x] Sync automático opcional (ao abrir, ao fechar, a cada X minutos)
- [x] Tratamento de conflitos simples (manter as duas versões e avisar)
- [x] Configuração de remoto e credenciais (SSH ou token)
- Usa o `git` do sistema (chaves SSH e credenciais de sempre). No Android (e no PC sem `git`) usa a libgit2 embutida (v0.4).

## v0.4 — Android de verdade

- [x] Estágio `android` no Dockerfile (SDK + NDK) para gerar o APK em container
- [x] Build do APK (aarch64, armv7, x86_64), assinado com uma chave fixa para atualizar sem desinstalar
- [x] Escolher pasta no armazenamento do celular (ex.: `Documents/Doppo`, com "acesso a todos os arquivos")
- [x] Sync Git no Android com a libgit2 embutida (HTTPS + token); também vale no PC sem `git`
- [x] Compartilhar texto de outros apps para o Doppo (vira nota em `Compartilhadas/`)
- [x] Ajustes de toque: deslizar da borda para abrir a lateral, botões e campos maiores, respeitar barras do sistema
- [x] Sync ao sair do app e ao voltar (no celular o app não "fecha")
- [ ] Botão "voltar" do Android fechar a lateral / diálogos antes de sair do app
- [ ] Mover notas pelo toque (arrastar e soltar não funciona em tela de toque)

## v0.5 — Migração

- [ ] Importador do Evernote (`.enex` → `.md`, mantendo cadernos como pastas)
- [ ] Importador do OneNote (via exportação / Microsoft Graph)
- [ ] Imagens e anexos (pasta `_anexos` ao lado da nota)

## Depois

- [ ] Links entre notas (`[[Nome da nota]]`) e lista de "mencionado em"
- [ ] Tags (`#tag`) com filtro
- [ ] Notas fixadas e recentes
- [ ] Modo navegador com cofre real (File System Access API ou servidor próprio)
- [ ] Servidor próprio opcional para sync sem Git (aí sim roda em Docker: imagem com a versão web + API)
- [ ] CI no GitHub Actions usando o mesmo Dockerfile (testes em cada PR, pacotes em cada release)
- [ ] Integração com IA (busca semântica, resumo) usando os próprios arquivos

## Decisões tomadas

- **Stack:** Tauri 2 + TypeScript (Vite, sem framework de UI por enquanto). Flutter foi considerado; Tauri ganhou por reaproveitar JS/TS, gerar apps menores e rodar a mesma interface no navegador.
- **Formato:** um arquivo `.md` por nota; pastas do sistema = pastas do app.
- **Docker:** usado como ambiente de build, não para rodar o app (que é desktop/celular). Container de execução só quando existir servidor/versão web.
- **Ocultos:** tudo que começa com `.` é ignorado (`.git`, `.obsidian`...), então o cofre pode ser aberto também no Obsidian.
