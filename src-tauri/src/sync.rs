//! Sincronização do cofre com um repositório Git privado.
//!
//! Usa o `git` instalado no sistema, então as chaves SSH, o ssh-agent e os
//! "credential helpers" que você já usa no terminal funcionam aqui também.
//! Para HTTPS dá para informar um token, que é passado ao git só durante o
//! comando (nunca fica gravado no `.git/config`).
//!
//! Um "Sincronizar" faz:
//! 1. `git add -A` + commit de tudo que mudou no cofre;
//! 2. `git fetch` + merge do remoto;
//! 3. se a mesma nota mudou nos dois lados, **as duas versões ficam**: a
//!    local no lugar, a remota numa cópia `Nota (conflito AAAA-MM-DD HHhMM).md`;
//! 4. `git push`.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde::Serialize;

const REMOTE: &str = "origin";

/// Resultado de uma sincronização, mostrado na interface.
#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    /// Havia mudanças locais e elas viraram um commit.
    pub committed: bool,
    /// Arquivos que mudaram por causa do que veio do remoto.
    pub received: usize,
    /// O push foi feito.
    pub pushed: bool,
    /// Há um remoto configurado (sem ele o sync só faz o commit local).
    pub has_remote: bool,
    /// Cópias criadas para guardar a versão remota em conflitos.
    pub conflicts: Vec<String>,
}

/// Situação do cofre, para a tela de configuração.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub git_available: bool,
    pub is_repo: bool,
    pub remote: Option<String>,
    pub branch: Option<String>,
    /// "git" (o do sistema) ou "libgit2" (embutida; Android).
    pub engine: &'static str,
}

pub type SyncResult<T> = Result<T, String>;

/// Executa comandos git dentro do cofre.
pub struct Git<'a> {
    dir: &'a Path,
    token: Option<&'a str>,
}

impl<'a> Git<'a> {
    pub fn new(dir: &'a Path, token: Option<&'a str>) -> Self {
        let token = token.filter(|t| !t.trim().is_empty());
        Self { dir, token }
    }

    fn command<I, S>(&self, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = Command::new("git");
        cmd.current_dir(self.dir)
            .stdin(Stdio::null())
            // Nomes com acento aparecem como texto, não como "\303\251".
            .args(["-c", "core.quotepath=false"])
            // Rede lenta demais: desiste em vez de travar o app.
            .args([
                "-c",
                "http.lowSpeedLimit=1000",
                "-c",
                "http.lowSpeedTime=30",
            ])
            // Nunca pedir senha num terminal que não existe.
            .env("GIT_TERMINAL_PROMPT", "0")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE");
        if std::env::var_os("GIT_SSH_COMMAND").is_none() {
            cmd.env(
                "GIT_SSH_COMMAND",
                "ssh -o BatchMode=yes -o StrictHostKeyChecking=accept-new -o ConnectTimeout=20",
            );
        }
        if let Some(token) = self.token {
            // O token vai por variável de ambiente para um helper de uma linha,
            // então não aparece na lista de processos nem no .git/config.
            cmd.env("DOPPO_GIT_TOKEN", token.trim()).args([
                "-c",
                "credential.helper=",
                "-c",
                "credential.helper=!f() { test \"$1\" = get && echo username=doppo && echo \"password=$DOPPO_GIT_TOKEN\"; }; f",
            ]);
        }
        cmd.args(args);
        cmd
    }

    fn output<I, S>(&self, args: I) -> SyncResult<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command(args).output().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "o git não está instalado (Fedora: sudo dnf install git)".to_string()
            } else {
                format!("não deu para rodar o git: {e}")
            }
        })
    }

    /// Roda e devolve a saída; erro com a mensagem do git se falhar.
    fn run<I, S>(&self, args: I) -> SyncResult<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let out = self.output(args)?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(git_error(&out))
        }
    }

    /// Roda e diz só se deu certo.
    fn check<I, S>(&self, args: I) -> SyncResult<bool>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        Ok(self.output(args)?.status.success())
    }

    fn git_dir(&self) -> PathBuf {
        self.dir.join(".git")
    }

    pub fn is_repo(&self) -> bool {
        self.git_dir().exists()
    }

    pub fn remote_url(&self) -> Option<String> {
        if !self.is_repo() {
            return None;
        }
        self.run(["remote", "get-url", REMOTE])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    fn branch(&self) -> SyncResult<String> {
        Ok(self
            .run(["symbolic-ref", "--short", "HEAD"])
            .map_err(|_| "o cofre não está em nenhum branch (HEAD solto); resolva no terminal")?
            .trim()
            .to_string())
    }

    fn head(&self) -> Option<String> {
        self.run(["rev-parse", "-q", "--verify", "HEAD"])
            .ok()
            .map(|s| s.trim().to_string())
    }

    /// Transforma a pasta num repositório, se ainda não for.
    pub fn ensure_repo(&self) -> SyncResult<()> {
        if !self.is_repo() {
            self.run(["init", "-q", "-b", "main"])?;
            let ignore = self.dir.join(".gitignore");
            if !ignore.exists() {
                std::fs::write(
                    &ignore,
                    "# Temporários do Doppo e do sistema\n*.tmp\n.DS_Store\n",
                )
                .map_err(|e| e.to_string())?;
            }
        }
        // Sem nome/e-mail o git se recusa a fazer commit.
        if !self.check(["config", "user.email"])? {
            self.run(["config", "user.email", &format!("doppo@{}", hostname())])?;
        }
        if !self.check(["config", "user.name"])? {
            self.run(["config", "user.name", "Doppo"])?;
        }
        Ok(())
    }

    /// Define (ou remove, com texto vazio) o endereço do repositório remoto.
    pub fn set_remote(&self, url: &str) -> SyncResult<()> {
        let url = url.trim();
        let current = self.remote_url();
        if url.is_empty() {
            if current.is_some() {
                self.run(["remote", "remove", REMOTE])?;
            }
            return Ok(());
        }
        self.ensure_repo()?;
        match current {
            Some(c) if c == url => Ok(()),
            Some(_) => self.run(["remote", "set-url", REMOTE, url]).map(drop),
            None => self.run(["remote", "add", REMOTE, url]).map(drop),
        }
    }

    pub fn status(&self) -> SyncStatus {
        let git_available = git_installed();
        let is_repo = self.is_repo();
        SyncStatus {
            git_available,
            is_repo,
            remote: self.remote_url(),
            branch: if git_available && is_repo {
                self.branch().ok()
            } else {
                None
            },
            engine: "git",
        }
    }

    /// Commit de tudo que mudou. Retorna se havia algo para salvar.
    fn commit_all(&self, message: &str) -> SyncResult<bool> {
        self.run(["add", "-A"])?;
        if self.check(["diff", "--cached", "--quiet"])? {
            return Ok(false);
        }
        self.run(["commit", "-q", "--no-verify", "-m", message])?;
        Ok(true)
    }

    /// Resolve um merge com conflitos guardando as duas versões.
    /// Retorna os caminhos das cópias criadas.
    fn resolve_conflicts(&self, stamp: &str) -> SyncResult<Vec<String>> {
        // Linhas "modo sha estágio\tcaminho", separadas por \0.
        // Estágio 2 = versão local ("ours"), 3 = versão remota ("theirs").
        let listing = self.run(["ls-files", "-u", "-z"])?;
        let mut stages: BTreeMap<String, BTreeMap<u8, String>> = BTreeMap::new();
        for line in listing.split('\0').filter(|l| !l.is_empty()) {
            let Some((meta, path)) = line.split_once('\t') else {
                continue;
            };
            let mut parts = meta.split_whitespace();
            let (_, Some(sha), Some(stage)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            let Ok(stage) = stage.parse::<u8>() else {
                continue;
            };
            stages
                .entry(path.to_string())
                .or_default()
                .insert(stage, sha.to_string());
        }

        let mut copies = Vec::new();
        for (path, by_stage) in &stages {
            match (by_stage.get(&2), by_stage.get(&3)) {
                (Some(_), Some(theirs)) => {
                    // Local fica no lugar; remota vira uma cópia ao lado.
                    self.run(["checkout", "--ours", "--", path])?;
                    let copy = self.conflict_copy_path(path, stamp);
                    let blob = self.output(["cat-file", "blob", theirs])?;
                    if !blob.status.success() {
                        return Err(git_error(&blob));
                    }
                    let abs = self.dir.join(&copy);
                    if let Some(parent) = abs.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    std::fs::write(&abs, &blob.stdout).map_err(|e| e.to_string())?;
                    self.run(["add", "--", path, &copy])?;
                    copies.push(copy);
                }
                // Apagada aqui, alterada lá: a alteração vence (nada se perde).
                (None, Some(_)) => {
                    self.run(["checkout", "--theirs", "--", path])?;
                    self.run(["add", "--", path])?;
                }
                // Alterada aqui, apagada lá: mantém a local.
                (Some(_), None) => {
                    self.run(["checkout", "--ours", "--", path])?;
                    self.run(["add", "--", path])?;
                }
                // Apagada dos dois lados.
                (None, None) => {
                    self.run(["rm", "-q", "--cached", "--ignore-unmatch", "--", path])?;
                }
            }
        }
        Ok(copies)
    }

    fn conflict_copy_path(&self, path: &str, stamp: &str) -> String {
        conflict_copy_name(path, stamp, |p| self.dir.join(p).exists())
    }

    /// Termina um merge que ficou pela metade (app fechado no meio, por exemplo).
    fn finish_pending_merge(&self, stamp: &str, conflicts: &mut Vec<String>) -> SyncResult<()> {
        if self.git_dir().join("rebase-merge").exists()
            || self.git_dir().join("rebase-apply").exists()
        {
            return Err("há um rebase em andamento no cofre; termine ou cancele no terminal (git rebase --abort)".into());
        }
        if self.git_dir().join("MERGE_HEAD").exists() {
            conflicts.extend(self.resolve_conflicts(stamp)?);
            self.run(["add", "-A"])?;
            self.run(["commit", "-q", "--no-verify", "--no-edit"])?;
        }
        Ok(())
    }

    /// Traz o que há no remoto. Retorna quantos arquivos mudaram.
    fn merge_remote(
        &self,
        branch: &str,
        stamp: &str,
        conflicts: &mut Vec<String>,
    ) -> SyncResult<usize> {
        let remote_ref = format!("refs/remotes/{REMOTE}/{branch}");
        if !self.check(["rev-parse", "-q", "--verify", &remote_ref])? {
            // Remoto vazio (ou sem este branch): nada para trazer.
            return Ok(0);
        }
        let before = self.head();
        let Some(before) = before else {
            // Cofre sem nenhum commit (estava vazio): só pega o remoto.
            self.run(["reset", "-q", "--hard", &remote_ref])?;
            return Ok(self
                .run(["ls-files"])?
                .lines()
                .filter(|l| !l.is_empty())
                .count());
        };
        let message = format!("Doppo: mesclar {REMOTE}/{branch}");
        let merge = self.output([
            "merge",
            "-q",
            "--no-edit",
            "--no-verify",
            "--allow-unrelated-histories",
            "-m",
            &message,
            &remote_ref,
        ])?;
        if !merge.status.success() {
            let unmerged = self.run(["ls-files", "-u"])?;
            if unmerged.trim().is_empty() {
                let err = git_error(&merge);
                let _ = self.check(["merge", "--abort"]);
                return Err(err);
            }
            conflicts.extend(self.resolve_conflicts(stamp)?);
            self.run(["add", "-A"])?;
            self.run(["commit", "-q", "--no-verify", "--no-edit"])?;
        }
        let after = self.head().unwrap_or_default();
        if after == before {
            return Ok(0);
        }
        Ok(self
            .run(["diff", "--name-only", "-z", &before, &after])?
            .split('\0')
            .filter(|l| !l.is_empty())
            .count())
    }

    /// Sincroniza o cofre. `stamp` (ex.: "2026-12-18 21h30") vai no commit e
    /// no nome das cópias de conflito.
    pub fn sync(&self, stamp: &str) -> SyncResult<SyncReport> {
        self.ensure_repo()?;
        let mut report = SyncReport::default();
        self.finish_pending_merge(stamp, &mut report.conflicts)?;
        report.committed = self.commit_all(&format!("Doppo: {} {stamp}", hostname()))?;

        if self.remote_url().is_none() {
            return Ok(report);
        }
        report.has_remote = true;
        let branch = self.branch()?;

        // Se alguém enviar algo entre o nosso fetch e o push, o push é recusado:
        // aí busca de novo e tenta outra vez.
        let mut last_err = String::new();
        for _ in 0..3 {
            self.run(["fetch", "-q", "--prune", REMOTE])?;
            report.received += self.merge_remote(&branch, stamp, &mut report.conflicts)?;
            if self.head().is_none() {
                // Nada local e nada remoto: não há o que enviar.
                return Ok(report);
            }
            let push = self.output([
                "push",
                "-q",
                "-u",
                REMOTE,
                &format!("HEAD:refs/heads/{branch}"),
            ])?;
            if push.status.success() {
                report.pushed = true;
                return Ok(report);
            }
            last_err = git_error(&push);
        }
        Err(last_err)
    }
}

/// O `git` está instalado e roda?
pub fn git_installed() -> bool {
    Command::new("git")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// `Pasta/Nota.md` → `Pasta/Nota (conflito 2026-12-18 21h30).md`, sem repetir
/// nome (`exists` diz se um caminho relativo já está ocupado).
pub fn conflict_copy_name(path: &str, stamp: &str, exists: impl Fn(&str) -> bool) -> String {
    let (dir, file) = match path.rfind('/') {
        Some(i) => (&path[..=i], &path[i + 1..]),
        None => ("", path),
    };
    let (stem, ext) = match file.rfind('.') {
        Some(i) if i > 0 => (&file[..i], &file[i..]),
        _ => (file, ""),
    };
    let stamp = stamp.replace(['/', '\\', ':'], "-");
    let mut n = 1;
    loop {
        let suffix = if n == 1 {
            format!(" (conflito {stamp})")
        } else {
            format!(" (conflito {stamp} {n})")
        };
        let candidate = format!("{dir}{stem}{suffix}{ext}");
        if !exists(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Mensagem de erro curta a partir do stderr do git.
fn git_error(out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("hint:"))
        .collect();
    let text = lines.join(" ");
    let lower = text.to_lowercase();
    if lower.contains("could not read username")
        || lower.contains("authentication failed")
        || lower.contains("permission denied (publickey")
        || lower.contains("terminal prompts disabled")
    {
        return format!(
            "o servidor recusou o acesso: confira a chave SSH (ssh-agent) ou o token. Detalhe: {text}"
        );
    }
    if lower.contains("could not resolve host") || lower.contains("connection timed out") {
        return format!("sem conexão com o servidor ({text})");
    }
    if text.is_empty() {
        format!("o git falhou ({})", out.status)
    } else {
        text
    }
}

/// Nome da máquina, para o commit. No Android não há /etc/hostname.
pub fn hostname() -> String {
    if cfg!(target_os = "android") {
        return "android".to_string();
    }
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "doppo".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "doppo-sync-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Um remoto "bare" e dois cofres (duas máquinas) apontando para ele.
    fn setup() -> (PathBuf, PathBuf, PathBuf) {
        let remote = temp_dir("remote");
        Command::new("git")
            .args(["init", "-q", "--bare", "-b", "main"])
            .current_dir(&remote)
            .status()
            .unwrap();
        let a = temp_dir("a");
        let b = temp_dir("b");
        let url = remote.to_string_lossy().into_owned();
        Git::new(&a, None).set_remote(&url).unwrap();
        Git::new(&b, None).set_remote(&url).unwrap();
        (remote, a, b)
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn read(dir: &Path, rel: &str) -> String {
        fs::read_to_string(dir.join(rel)).unwrap()
    }

    #[test]
    fn sem_remoto_so_faz_commit_local() {
        let dir = temp_dir("local");
        write(&dir, "Nota.md", "# oi\n");
        let git = Git::new(&dir, None);
        let r = git.sync("2026-12-18 10h00").unwrap();
        assert!(r.committed && !r.has_remote && !r.pushed);
        assert!(dir.join(".git").exists());
        assert!(dir.join(".gitignore").exists());
        // Nada mudou: segunda vez não faz commit.
        assert!(!git.sync("2026-12-18 10h01").unwrap().committed);
    }

    #[test]
    fn envia_e_recebe_entre_duas_maquinas() {
        let (_remote, a, b) = setup();
        write(&a, "Linux/Comandos ção.md", "# comandos\n");
        let r = Git::new(&a, None).sync("s1").unwrap();
        assert!(r.committed && r.pushed);

        let r = Git::new(&b, None).sync("s2").unwrap();
        assert_eq!(r.received, 1); // a nota (o .gitignore é igual nos dois)
        assert_eq!(read(&b, "Linux/Comandos ção.md"), "# comandos\n");

        write(&b, "Linux/Comandos ção.md", "# comandos\n\n- ip a\n");
        write(&b, "Nova.md", "nova\n");
        Git::new(&b, None).sync("s3").unwrap();
        let r = Git::new(&a, None).sync("s4").unwrap();
        assert_eq!(r.received, 2);
        assert!(read(&a, "Linux/Comandos ção.md").contains("ip a"));
        assert!(r.conflicts.is_empty());
    }

    #[test]
    fn cofres_que_ja_tinham_notas_se_juntam() {
        let (_remote, a, b) = setup();
        write(&a, "De A.md", "a\n");
        write(&b, "De B.md", "b\n");
        Git::new(&a, None).sync("s1").unwrap();
        let r = Git::new(&b, None).sync("s2").unwrap();
        assert!(r.pushed);
        Git::new(&a, None).sync("s3").unwrap();
        for dir in [&a, &b] {
            assert!(dir.join("De A.md").exists() && dir.join("De B.md").exists());
        }
    }

    #[test]
    fn conflito_mantem_as_duas_versoes() {
        let (_remote, a, b) = setup();
        write(&a, "Pasta/Nota.md", "linha\n");
        Git::new(&a, None).sync("s1").unwrap();
        Git::new(&b, None).sync("s2").unwrap();

        write(&a, "Pasta/Nota.md", "versão de A\n");
        write(&b, "Pasta/Nota.md", "versão de B\n");
        Git::new(&a, None).sync("s3").unwrap();
        let r = Git::new(&b, None).sync("2026-12-18 21h30").unwrap();
        assert_eq!(
            r.conflicts,
            vec!["Pasta/Nota (conflito 2026-12-18 21h30).md"]
        );
        assert!(r.pushed);
        // A local fica no lugar, a remota na cópia.
        assert_eq!(read(&b, "Pasta/Nota.md"), "versão de B\n");
        assert_eq!(
            read(&b, "Pasta/Nota (conflito 2026-12-18 21h30).md"),
            "versão de A\n"
        );

        // A outra máquina recebe as duas.
        Git::new(&a, None).sync("s5").unwrap();
        assert_eq!(read(&a, "Pasta/Nota.md"), "versão de B\n");
        assert_eq!(
            read(&a, "Pasta/Nota (conflito 2026-12-18 21h30).md"),
            "versão de A\n"
        );
    }

    #[test]
    fn apagar_de_um_lado_e_editar_do_outro_mantem_a_edicao() {
        let (_remote, a, b) = setup();
        write(&a, "Nota.md", "1\n");
        Git::new(&a, None).sync("s1").unwrap();
        Git::new(&b, None).sync("s2").unwrap();

        fs::remove_file(a.join("Nota.md")).unwrap();
        write(&b, "Nota.md", "editada\n");
        Git::new(&a, None).sync("s3").unwrap();
        let r = Git::new(&b, None).sync("s4").unwrap();
        assert!(r.pushed);
        assert_eq!(read(&b, "Nota.md"), "editada\n");
        Git::new(&a, None).sync("s5").unwrap();
        assert_eq!(read(&a, "Nota.md"), "editada\n");
    }

    #[test]
    fn remoto_e_removido_com_texto_vazio() {
        let (_remote, a, _b) = setup();
        let git = Git::new(&a, None);
        assert!(git.remote_url().is_some());
        git.set_remote("").unwrap();
        assert!(git.remote_url().is_none());
        assert!(git.status().is_repo);
    }

    #[test]
    fn nome_da_copia_nao_repete() {
        let dir = temp_dir("copia");
        write(&dir, "N (conflito x).md", "");
        let git = Git::new(&dir, None);
        assert_eq!(git.conflict_copy_path("N.md", "x"), "N (conflito x 2).md");
        assert_eq!(
            git.conflict_copy_path("a/sem-ext", "x"),
            "a/sem-ext (conflito x)"
        );
    }
}
