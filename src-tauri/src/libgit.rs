//! Sincronização com Git usando a libgit2 (embutida no app).
//!
//! É o mesmo fluxo de [`crate::sync`] (commit + fetch + merge + push, sem
//! perder nada em conflitos), mas sem precisar do `git` instalado. Usada no
//! Android, onde não existe `git`, e no desktop quando o `git` não está
//! instalado.
//!
//! Autenticação: HTTPS com token (GitHub, GitLab, Gitea...). No desktop,
//! endereços SSH também funcionam via ssh-agent quando a libgit2 tem SSH; no
//! Android use HTTPS + token.

use std::path::Path;

use git2::{
    Commit, Cred, CredentialType, FetchOptions, Index, IndexAddOption, IndexEntry, MergeOptions,
    PushOptions, RemoteCallbacks, Repository, RepositoryInitOptions, Signature, build,
};

use crate::sync::{SyncReport, SyncResult, SyncStatus, conflict_copy_name, hostname};

const REMOTE: &str = "origin";

fn err(e: git2::Error) -> String {
    let msg = e.message().to_string();
    let lower = msg.to_lowercase();
    if e.class() == git2::ErrorClass::Http && (lower.contains("401") || lower.contains("403"))
        || lower.contains("authentication")
        || lower.contains("credentials")
    {
        return format!("o servidor recusou o acesso: confira o token. Detalhe: {msg}");
    }
    if lower.contains("unsupported url protocol") || lower.contains("unsupported url") {
        return format!(
            "este endereço não é suportado aqui; use HTTPS (https://...) com um token. Detalhe: {msg}"
        );
    }
    if lower.contains("failed to resolve") || lower.contains("could not resolve") {
        return format!("sem conexão com o servidor ({msg})");
    }
    msg
}

/// Configura os certificados raiz para HTTPS. No Android a OpenSSL embutida
/// não acha os certificados do sistema, então gravamos os da Mozilla num
/// arquivo e apontamos a libgit2 para ele. Chamar uma vez ao iniciar.
#[cfg(target_os = "android")]
pub fn setup_tls(data_dir: &Path) -> Result<(), String> {
    use std::fmt::Write;
    let mut pem = String::new();
    for cert in webpki_root_certs::TLS_SERVER_ROOT_CERTS {
        pem.push_str("-----BEGIN CERTIFICATE-----\n");
        let b64 = base64(cert.as_ref());
        for chunk in b64.as_bytes().chunks(64) {
            let _ = writeln!(pem, "{}", std::str::from_utf8(chunk).unwrap_or_default());
        }
        pem.push_str("-----END CERTIFICATE-----\n");
    }
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let path = data_dir.join("cacert.pem");
    std::fs::write(&path, pem).map_err(|e| e.to_string())?;
    // SAFETY: chamado na inicialização, antes de qualquer operação de rede.
    unsafe { git2::opts::set_ssl_cert_file(&path) }.map_err(err)
}

#[cfg(any(target_os = "android", test))]
fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

pub struct LibGit<'a> {
    dir: &'a Path,
    token: Option<&'a str>,
}

impl<'a> LibGit<'a> {
    pub fn new(dir: &'a Path, token: Option<&'a str>) -> Self {
        let token = token.map(str::trim).filter(|t| !t.is_empty());
        Self { dir, token }
    }

    fn open(&self) -> Option<Repository> {
        if !self.dir.join(".git").exists() {
            return None;
        }
        Repository::open(self.dir).ok()
    }

    pub fn remote_url(&self) -> Option<String> {
        let repo = self.open()?;
        let remote = repo.find_remote(REMOTE).ok()?;
        remote
            .url()
            .ok()
            .map(str::to_string)
            .filter(|s| !s.is_empty())
    }

    /// Abre o repositório do cofre, criando se ainda não existir.
    pub fn ensure_repo(&self) -> SyncResult<Repository> {
        let repo = match self.open() {
            Some(r) => r,
            None => {
                let mut opts = RepositoryInitOptions::new();
                opts.initial_head("main");
                let repo = Repository::init_opts(self.dir, &opts).map_err(err)?;
                let ignore = self.dir.join(".gitignore");
                if !ignore.exists() {
                    std::fs::write(
                        &ignore,
                        "# Temporários do Doppo e do sistema\n*.tmp\n.DS_Store\n",
                    )
                    .map_err(|e| e.to_string())?;
                }
                repo
            }
        };
        // Sem nome/e-mail não dá para fazer commit.
        let mut config = repo.config().map_err(err)?;
        if config.get_string("user.email").is_err() {
            config
                .set_str("user.email", &format!("doppo@{}", hostname()))
                .map_err(err)?;
        }
        if config.get_string("user.name").is_err() {
            config.set_str("user.name", "Doppo").map_err(err)?;
        }
        drop(config);
        Ok(repo)
    }

    pub fn set_remote(&self, url: &str) -> SyncResult<()> {
        let url = url.trim();
        let current = self.remote_url();
        if url.is_empty() {
            if current.is_some()
                && let Some(repo) = self.open()
            {
                repo.remote_delete(REMOTE).map_err(err)?;
            }
            return Ok(());
        }
        let repo = self.ensure_repo()?;
        match current {
            Some(c) if c == url => Ok(()),
            Some(_) => repo.remote_set_url(REMOTE, url).map_err(err),
            None => repo.remote(REMOTE, url).map(drop).map_err(err),
        }
    }

    pub fn status(&self) -> SyncStatus {
        let repo = self.open();
        SyncStatus {
            git_available: true,
            is_repo: repo.is_some(),
            remote: self.remote_url(),
            branch: repo.as_ref().and_then(|r| branch_name(r).ok()),
            engine: "libgit2",
        }
    }

    fn callbacks(&self) -> RemoteCallbacks<'a> {
        let token = self.token;
        let mut tries = 0;
        let mut cb = RemoteCallbacks::new();
        cb.credentials(move |_url, user, allowed| {
            tries += 1;
            if tries > 3 {
                return Err(git2::Error::from_str(
                    "authentication failed: o servidor recusou as credenciais",
                ));
            }
            if allowed.contains(CredentialType::USER_PASS_PLAINTEXT)
                && let Some(t) = token
            {
                return Cred::userpass_plaintext("doppo", t);
            }
            if allowed.contains(CredentialType::SSH_KEY) {
                return Cred::ssh_key_from_agent(user.unwrap_or("git"));
            }
            if allowed.contains(CredentialType::USERNAME) {
                return Cred::username(user.unwrap_or("git"));
            }
            Err(git2::Error::from_str(
                "authentication failed: o servidor pediu login; informe um token",
            ))
        });
        cb
    }

    fn signature(repo: &Repository) -> SyncResult<Signature<'static>> {
        repo.signature()
            .or_else(|_| Signature::now("Doppo", &format!("doppo@{}", hostname())))
            .map_err(err)
    }

    /// Commit de tudo que mudou. Retorna se havia algo para salvar.
    fn commit_all(&self, repo: &Repository, message: &str) -> SyncResult<bool> {
        let mut index = repo.index().map_err(err)?;
        index
            .add_all(["*"], IndexAddOption::DEFAULT, None)
            .map_err(err)?;
        // Remove do índice o que foi apagado do disco.
        index.update_all(["*"], None).map_err(err)?;
        index.write().map_err(err)?;
        let tree_id = index.write_tree().map_err(err)?;
        let parent = head_commit(repo);
        if let Some(p) = &parent
            && p.tree_id() == tree_id
        {
            return Ok(false);
        }
        if parent.is_none() && index.is_empty() {
            return Ok(false);
        }
        let tree = repo.find_tree(tree_id).map_err(err)?;
        let sig = Self::signature(repo)?;
        let parents: Vec<&Commit> = parent.iter().collect();
        repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &parents)
            .map_err(err)?;
        Ok(true)
    }

    fn fetch(&self, repo: &Repository) -> SyncResult<()> {
        let mut remote = repo.find_remote(REMOTE).map_err(err)?;
        let mut opts = FetchOptions::new();
        opts.remote_callbacks(self.callbacks());
        opts.prune(git2::FetchPrune::On);
        let mut proxy = git2::ProxyOptions::new();
        proxy.auto();
        opts.proxy_options(proxy);
        let refspec = format!("+refs/heads/*:refs/remotes/{REMOTE}/*");
        remote
            .fetch(&[&refspec], Some(&mut opts), None)
            .map_err(err)
    }

    /// Envia o branch. `Ok(false)` se o servidor recusou (alguém enviou antes).
    fn push(&self, repo: &Repository, branch: &str) -> SyncResult<bool> {
        let mut remote = repo.find_remote(REMOTE).map_err(err)?;
        let rejected = std::cell::RefCell::new(None::<String>);
        let mut cb = self.callbacks();
        cb.push_update_reference(|_, status| {
            if let Some(s) = status {
                *rejected.borrow_mut() = Some(s.to_string());
            }
            Ok(())
        });
        let mut opts = PushOptions::new();
        opts.remote_callbacks(cb);
        let mut proxy = git2::ProxyOptions::new();
        proxy.auto();
        opts.proxy_options(proxy);
        let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
        match remote.push(&[&spec], Some(&mut opts)) {
            Ok(()) => {}
            Err(e) if e.code() == git2::ErrorCode::NotFastForward => return Ok(false),
            Err(e) if e.message().contains("non-fast-forward") => return Ok(false),
            Err(e) => return Err(err(e)),
        }
        drop(opts);
        Ok(rejected.into_inner().is_none())
    }

    /// Traz o que há no remoto. Retorna quantos arquivos mudaram.
    fn merge_remote(
        &self,
        repo: &Repository,
        branch: &str,
        stamp: &str,
        conflicts: &mut Vec<String>,
    ) -> SyncResult<usize> {
        let remote_ref = format!("refs/remotes/{REMOTE}/{branch}");
        let Ok(theirs_id) = repo.refname_to_id(&remote_ref) else {
            return Ok(0); // remoto vazio
        };
        let theirs = repo.find_commit(theirs_id).map_err(err)?;
        let local_ref = format!("refs/heads/{branch}");

        let Some(ours) = head_commit(repo) else {
            // Cofre sem nenhum commit: só pega o remoto.
            repo.reference(&local_ref, theirs_id, true, "Doppo: clonar")
                .map_err(err)?;
            repo.set_head(&local_ref).map_err(err)?;
            repo.checkout_head(Some(build::CheckoutBuilder::new().force()))
                .map_err(err)?;
            return Ok(count_files(&theirs.tree().map_err(err)?));
        };
        if ours.id() == theirs_id
            || repo
                .graph_descendant_of(ours.id(), theirs_id)
                .map_err(err)?
        {
            return Ok(0); // já temos tudo
        }

        let new_id = if repo
            .graph_descendant_of(theirs_id, ours.id())
            .map_err(err)?
        {
            theirs_id // avanço rápido
        } else {
            let ancestor = match repo.merge_base(ours.id(), theirs_id) {
                Ok(base) => repo.find_commit(base).map_err(err)?.tree().map_err(err)?,
                // Históricos sem nada em comum: compara com uma árvore vazia.
                Err(_) => {
                    let empty = repo.treebuilder(None).map_err(err)?.write().map_err(err)?;
                    repo.find_tree(empty).map_err(err)?
                }
            };
            let mut index = repo
                .merge_trees(
                    &ancestor,
                    &ours.tree().map_err(err)?,
                    &theirs.tree().map_err(err)?,
                    Some(&MergeOptions::new()),
                )
                .map_err(err)?;
            if index.has_conflicts() {
                conflicts.extend(self.resolve_conflicts(&mut index, stamp)?);
            }
            let tree_id = index.write_tree_to(repo).map_err(err)?;
            let tree = repo.find_tree(tree_id).map_err(err)?;
            let sig = Self::signature(repo)?;
            repo.commit(
                None,
                &sig,
                &sig,
                &format!("Doppo: mesclar {REMOTE}/{branch}"),
                &tree,
                &[&ours, &theirs],
            )
            .map_err(err)?
        };

        // O disco está igual ao último commit (acabamos de salvar tudo), então
        // dá para sobrescrever com a versão mesclada.
        let new_commit = repo.find_commit(new_id).map_err(err)?;
        repo.checkout_tree(
            new_commit.as_object(),
            Some(build::CheckoutBuilder::new().force()),
        )
        .map_err(err)?;
        repo.reference(&local_ref, new_id, true, "Doppo: mesclar")
            .map_err(err)?;
        let diff = repo
            .diff_tree_to_tree(
                Some(&ours.tree().map_err(err)?),
                Some(&new_commit.tree().map_err(err)?),
                None,
            )
            .map_err(err)?;
        Ok(diff.deltas().len())
    }

    /// Mesma regra do sync com o `git`: local fica no lugar, remota vira cópia.
    fn resolve_conflicts(&self, index: &mut Index, stamp: &str) -> SyncResult<Vec<String>> {
        let list: Vec<git2::IndexConflict> = index
            .conflicts()
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        let mut copies = Vec::new();
        let mut taken: Vec<String> = Vec::new();
        for c in list {
            let path_of = |e: &IndexEntry| String::from_utf8_lossy(&e.path).into_owned();
            for e in [&c.ancestor, &c.our, &c.their].into_iter().flatten() {
                let _ = index.conflict_remove(Path::new(&path_of(e)));
            }
            match (c.our, c.their) {
                (Some(our), Some(mut their)) => {
                    let original = path_of(&their);
                    let exists = |p: &str| {
                        taken.iter().any(|t| t == p)
                            || index.get_path(Path::new(p), 0).is_some()
                            || self.dir.join(p).exists()
                    };
                    let copy = conflict_copy_name(&original, stamp, exists);
                    index.add(&stage0(our)).map_err(err)?;
                    their.path = copy.clone().into_bytes();
                    their.flags = (their.flags & !0x0fff) | (copy.len().min(0x0fff) as u16);
                    index.add(&stage0(their)).map_err(err)?;
                    taken.push(copy.clone());
                    copies.push(copy);
                }
                // Apagada aqui, alterada lá: a alteração vence. E vice-versa.
                (None, Some(e)) | (Some(e), None) => index.add(&stage0(e)).map_err(err)?,
                (None, None) => {}
            }
        }
        Ok(copies)
    }

    pub fn sync(&self, stamp: &str) -> SyncResult<SyncReport> {
        let repo = self.ensure_repo()?;
        if repo.state() != git2::RepositoryState::Clean {
            return Err(
                "há um merge ou rebase pela metade no cofre; termine ou cancele no terminal".into(),
            );
        }
        let mut report = SyncReport {
            committed: self.commit_all(&repo, &format!("Doppo: {} {stamp}", hostname()))?,
            ..Default::default()
        };
        if self.remote_url().is_none() {
            return Ok(report);
        }
        report.has_remote = true;
        let branch = branch_name(&repo)?;
        for _ in 0..3 {
            self.fetch(&repo)?;
            report.received += self.merge_remote(&repo, &branch, stamp, &mut report.conflicts)?;
            if head_commit(&repo).is_none() {
                return Ok(report);
            }
            if self.push(&repo, &branch)? {
                report.pushed = true;
                return Ok(report);
            }
        }
        Err("o servidor recusou o envio três vezes seguidas; tente de novo".into())
    }
}

fn head_commit(repo: &Repository) -> Option<Commit<'_>> {
    repo.head().ok()?.peel_to_commit().ok()
}

fn branch_name(repo: &Repository) -> SyncResult<String> {
    // HEAD pode apontar para um branch ainda sem commits ("unborn").
    let head = repo.find_reference("HEAD").map_err(err)?;
    let target = head
        .symbolic_target()
        .ok()
        .flatten()
        .ok_or("o cofre não está em nenhum branch (HEAD solto); resolva no terminal")?;
    Ok(target.trim_start_matches("refs/heads/").to_string())
}

fn count_files(tree: &git2::Tree) -> usize {
    let mut n = 0;
    let _ = tree.walk(git2::TreeWalkMode::PreOrder, |_, e| {
        if e.kind() == Some(git2::ObjectType::Blob) {
            n += 1;
        }
        git2::TreeWalkResult::Ok
    });
    n
}

/// Tira a marca de estágio (2 = local, 3 = remota) para a entrada valer como resolvida.
fn stage0(mut e: IndexEntry) -> IndexEntry {
    e.flags &= !0x3000;
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "doppo-libgit-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn setup() -> (PathBuf, PathBuf, PathBuf) {
        let remote = temp_dir("remote");
        let mut opts = RepositoryInitOptions::new();
        opts.bare(true).initial_head("main");
        Repository::init_opts(&remote, &opts).unwrap();
        let a = temp_dir("a");
        let b = temp_dir("b");
        let url = remote.to_string_lossy().into_owned();
        LibGit::new(&a, None).set_remote(&url).unwrap();
        LibGit::new(&b, None).set_remote(&url).unwrap();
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
    fn base64_confere() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn sem_remoto_so_faz_commit_local() {
        let dir = temp_dir("local");
        write(&dir, "Nota.md", "# oi\n");
        let git = LibGit::new(&dir, None);
        let r = git.sync("s1").unwrap();
        assert!(r.committed && !r.has_remote && !r.pushed);
        assert!(dir.join(".gitignore").exists());
        assert!(!git.sync("s2").unwrap().committed);
        assert_eq!(git.status().branch.as_deref(), Some("main"));
    }

    #[test]
    fn envia_recebe_e_apaga() {
        let (_r, a, b) = setup();
        write(&a, "Linux/Comandos ção.md", "# comandos\n");
        assert!(LibGit::new(&a, None).sync("s1").unwrap().pushed);

        let r = LibGit::new(&b, None).sync("s2").unwrap();
        assert!(r.received >= 1);
        assert_eq!(read(&b, "Linux/Comandos ção.md"), "# comandos\n");

        write(&b, "Linux/Comandos ção.md", "# comandos\n\n- ip a\n");
        write(&b, "Nova.md", "nova\n");
        LibGit::new(&b, None).sync("s3").unwrap();
        let r = LibGit::new(&a, None).sync("s4").unwrap();
        assert_eq!(r.received, 2);
        assert!(read(&a, "Linux/Comandos ção.md").contains("ip a"));

        fs::remove_file(a.join("Nova.md")).unwrap();
        LibGit::new(&a, None).sync("s5").unwrap();
        LibGit::new(&b, None).sync("s6").unwrap();
        assert!(!b.join("Nova.md").exists());
    }

    #[test]
    fn cofres_que_ja_tinham_notas_se_juntam() {
        let (_r, a, b) = setup();
        write(&a, "De A.md", "a\n");
        write(&b, "De B.md", "b\n");
        LibGit::new(&a, None).sync("s1").unwrap();
        assert!(LibGit::new(&b, None).sync("s2").unwrap().pushed);
        LibGit::new(&a, None).sync("s3").unwrap();
        for dir in [&a, &b] {
            assert!(dir.join("De A.md").exists() && dir.join("De B.md").exists());
        }
    }

    #[test]
    fn conflito_mantem_as_duas_versoes() {
        let (_r, a, b) = setup();
        write(&a, "Pasta/Nota.md", "linha\n");
        LibGit::new(&a, None).sync("s1").unwrap();
        LibGit::new(&b, None).sync("s2").unwrap();

        write(&a, "Pasta/Nota.md", "versão de A\n");
        write(&b, "Pasta/Nota.md", "versão de B\n");
        LibGit::new(&a, None).sync("s3").unwrap();
        let r = LibGit::new(&b, None).sync("2026-12-18 21h30").unwrap();
        assert_eq!(
            r.conflicts,
            vec!["Pasta/Nota (conflito 2026-12-18 21h30).md"]
        );
        assert!(r.pushed);
        assert_eq!(read(&b, "Pasta/Nota.md"), "versão de B\n");
        assert_eq!(
            read(&b, "Pasta/Nota (conflito 2026-12-18 21h30).md"),
            "versão de A\n"
        );

        LibGit::new(&a, None).sync("s5").unwrap();
        assert_eq!(read(&a, "Pasta/Nota.md"), "versão de B\n");
        assert_eq!(
            read(&a, "Pasta/Nota (conflito 2026-12-18 21h30).md"),
            "versão de A\n"
        );
    }

    #[test]
    fn apagar_de_um_lado_e_editar_do_outro_mantem_a_edicao() {
        let (_r, a, b) = setup();
        write(&a, "Nota.md", "1\n");
        LibGit::new(&a, None).sync("s1").unwrap();
        LibGit::new(&b, None).sync("s2").unwrap();
        fs::remove_file(a.join("Nota.md")).unwrap();
        write(&b, "Nota.md", "editada\n");
        LibGit::new(&a, None).sync("s3").unwrap();
        assert!(LibGit::new(&b, None).sync("s4").unwrap().pushed);
        assert_eq!(read(&b, "Nota.md"), "editada\n");
        LibGit::new(&a, None).sync("s5").unwrap();
        assert_eq!(read(&a, "Nota.md"), "editada\n");
    }

    /// O cofre do celular (libgit2) conversa com o do PC (git do sistema).
    #[test]
    fn conversa_com_o_git_do_sistema() {
        let (_r, a, b) = setup();
        write(&a, "Do celular.md", "a\n");
        LibGit::new(&a, None).sync("s1").unwrap();
        let r = crate::sync::Git::new(&b, None).sync("s2").unwrap();
        assert!(r.pushed);
        assert!(b.join("Do celular.md").exists());
        write(&b, "Do PC.md", "b\n");
        crate::sync::Git::new(&b, None).sync("s3").unwrap();
        LibGit::new(&a, None).sync("s4").unwrap();
        assert_eq!(read(&a, "Do PC.md"), "b\n");
    }

    #[test]
    fn remoto_e_removido_com_texto_vazio() {
        let (_r, a, _b) = setup();
        let git = LibGit::new(&a, None);
        assert!(git.remote_url().is_some());
        git.set_remote("").unwrap();
        assert!(git.remote_url().is_none());
    }
}
