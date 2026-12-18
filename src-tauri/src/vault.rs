//! Acesso ao cofre de notas no sistema de arquivos.

use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

/// Item da árvore: uma pasta ou uma nota (.md).
#[derive(Debug, Serialize, PartialEq)]
pub struct Entry {
    pub name: String,
    /// Caminho relativo ao cofre, com `/`.
    pub path: String,
    pub kind: EntryKind,
    pub children: Vec<Entry>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Folder,
    Note,
}

#[derive(Debug, Serialize)]
pub struct NoteContent {
    pub path: String,
    pub content: String,
}

pub struct Vault {
    root: PathBuf,
}

const WELCOME: &str = "# Bem-vindo ao Doppo\n\n\
Suas notas são arquivos Markdown nesta pasta. Crie pastas e subpastas à vontade.\n\n\
## Atalhos\n\n\
- `Ctrl+N`: nota nova\n\
- `Ctrl+P`: buscar\n\
- `Ctrl+E`: alternar editor / prévia\n\
- `Ctrl+S`: salvar (também salva sozinho)\n";

impl Vault {
    /// Abre (e cria, se preciso) o cofre na pasta indicada.
    pub fn open(root: PathBuf) -> Result<Self> {
        let is_new = !root.exists();
        fs::create_dir_all(&root)?;
        let root = root.canonicalize()?;
        let vault = Self { root };
        if is_new {
            vault.write_note("Bem-vindo.md", WELCOME)?;
        }
        Ok(vault)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Converte um caminho relativo em absoluto, recusando `..`, raízes e afins.
    fn resolve(&self, rel: &str) -> Result<PathBuf> {
        let rel = rel.trim_matches('/');
        if rel.is_empty() {
            return Err(Error::new(ErrorKind::InvalidInput, "caminho vazio"));
        }
        let mut out = self.root.clone();
        for comp in Path::new(rel).components() {
            match comp {
                Component::Normal(c) => {
                    let s = c.to_string_lossy();
                    if s.starts_with('.') {
                        return Err(Error::new(ErrorKind::InvalidInput, "nomes ocultos não são permitidos"));
                    }
                    out.push(c)
                }
                _ => return Err(Error::new(ErrorKind::InvalidInput, "caminho inválido")),
            }
        }
        Ok(out)
    }

    fn rel(&self, abs: &Path) -> String {
        abs.strip_prefix(&self.root)
            .unwrap_or(abs)
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    }

    pub fn list_tree(&self) -> Result<Vec<Entry>> {
        self.list_dir(&self.root)
    }

    fn list_dir(&self, dir: &Path) -> Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for item in fs::read_dir(dir)? {
            let item = item?;
            let name = item.file_name().to_string_lossy().into_owned();
            // Ignora ocultos (.git, .obsidian, etc.)
            if name.starts_with('.') {
                continue;
            }
            let path = item.path();
            let ft = item.file_type()?;
            if ft.is_dir() {
                entries.push(Entry {
                    name,
                    path: self.rel(&path),
                    kind: EntryKind::Folder,
                    children: self.list_dir(&path)?,
                });
            } else if ft.is_file() && name.to_lowercase().ends_with(".md") {
                entries.push(Entry {
                    name,
                    path: self.rel(&path),
                    kind: EntryKind::Note,
                    children: Vec::new(),
                });
            }
        }
        // Pastas primeiro, depois notas, em ordem alfabética.
        entries.sort_by(|a, b| {
            let ka = (a.kind == EntryKind::Note, a.name.to_lowercase());
            let kb = (b.kind == EntryKind::Note, b.name.to_lowercase());
            ka.cmp(&kb)
        });
        Ok(entries)
    }

    pub fn read_note(&self, rel: &str) -> Result<String> {
        fs::read_to_string(self.resolve(rel)?)
    }

    pub fn write_note(&self, rel: &str, content: &str) -> Result<()> {
        let path = self.resolve(rel)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Grava num temporário e renomeia, para não corromper a nota se algo falhar.
        let tmp = path.with_extension("md.tmp");
        fs::write(&tmp, content)?;
        fs::rename(&tmp, &path)
    }

    pub fn create_folder(&self, rel: &str) -> Result<()> {
        fs::create_dir_all(self.resolve(rel)?)
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<()> {
        let from = self.resolve(from)?;
        let to = self.resolve(to)?;
        if to.exists() {
            return Err(Error::new(ErrorKind::AlreadyExists, "já existe um item com esse nome"));
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(from, to)
    }

    pub fn delete(&self, rel: &str) -> Result<()> {
        let path = self.resolve(rel)?;
        if path.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        }
    }

    /// Todas as notas com conteúdo, para a busca.
    pub fn all_notes(&self) -> Result<Vec<NoteContent>> {
        let mut out = Vec::new();
        self.collect_notes(&self.list_tree()?, &mut out)?;
        Ok(out)
    }

    fn collect_notes(&self, entries: &[Entry], out: &mut Vec<NoteContent>) -> Result<()> {
        for e in entries {
            match e.kind {
                EntryKind::Folder => self.collect_notes(&e.children, out)?,
                EntryKind::Note => out.push(NoteContent {
                    path: e.path.clone(),
                    content: self.read_note(&e.path)?,
                }),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_vault() -> (Vault, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "doppo-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        (Vault::open(dir.clone()).unwrap(), dir)
    }

    #[test]
    fn cria_cofre_com_nota_de_boas_vindas() {
        let (v, dir) = temp_vault();
        let tree = v.list_tree().unwrap();
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].path, "Bem-vindo.md");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn grava_le_e_lista_em_subpastas() {
        let (v, dir) = temp_vault();
        v.write_note("Linux/Comandos/rede.md", "ip a").unwrap();
        v.create_folder("Vazia").unwrap();
        assert_eq!(v.read_note("Linux/Comandos/rede.md").unwrap(), "ip a");
        let tree = v.list_tree().unwrap();
        let names: Vec<_> = tree.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Linux", "Vazia", "Bem-vindo.md"]);
        assert_eq!(tree[0].children[0].children[0].path, "Linux/Comandos/rede.md");
        assert_eq!(v.all_notes().unwrap().len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn renomeia_e_apaga() {
        let (v, dir) = temp_vault();
        v.write_note("a.md", "x").unwrap();
        v.rename("a.md", "Pasta/b.md").unwrap();
        assert_eq!(v.read_note("Pasta/b.md").unwrap(), "x");
        assert!(v.rename("Bem-vindo.md", "Pasta/b.md").is_err());
        v.delete("Pasta").unwrap();
        assert!(v.read_note("Pasta/b.md").is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recusa_caminhos_fora_do_cofre() {
        let (v, dir) = temp_vault();
        assert!(v.read_note("../etc/passwd").is_err());
        assert!(v.read_note("/etc/passwd").is_err());
        assert!(v.write_note(".git/config", "x").is_err());
        assert!(v.write_note("", "x").is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
