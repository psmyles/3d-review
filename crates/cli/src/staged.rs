//! `--staged`: the models staged for the next commit, checked as they are
//! staged (AC15).
//!
//! What is staged, and the staged content of a file whose working copy has changed
//! since, come from `asset-rules` (`asset_rules::git`), which shells out to the
//! `git` on PATH - so the hook, Fork and CI read the index the way git itself does,
//! `GIT_INDEX_FILE` included. A model that has not changed since it was staged is
//! read in place.
//!
//! A glTF can keep its buffers in files of their own, and then all of them are the
//! model: staging any one of them stages it, its results are cached against every
//! one, and when any has changed since, they are all read from copies.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use asset_rules::git::{CheckedPath, Repo, StagedFile};
use review_batch::inputs::{fold_case, is_gltf, is_model};
use review_import::gltf::separate_files;

use crate::keys::cli as k;

/// The extensions a glTF's buffer goes by as a file of its own. A staged file with
/// one of them is what has the repository's other glTFs looked through.
const BUFFERS: [&str; 3] = ["bin", "glbin", "glbuf"];

/// The repository the current folder is in, and its staged models.
pub(crate) struct Staged {
    pub(crate) repo: Repo,
    /// Added or changed in the index, the model's own file or one it keeps a
    /// buffer in, in path order. Only models: every other staged file is another
    /// tool's or nobody's.
    pub(crate) models: Vec<StagedModel>,
}

/// A model as the next commit has it.
pub(crate) struct StagedModel {
    pub(crate) file: StagedFile,
    /// The files it keeps its buffers in, in the order it names them, or the name
    /// of the first that is not in the commit.
    buffers: Result<Vec<StagedFile>, String>,
}

/// The staged models of the repository the current folder is in, or why they
/// could not be listed.
pub(crate) fn gather() -> Result<Staged, String> {
    let failed = |error: io::Error| k::staged_failed(error.to_string());
    let repo = Repo::discover(Path::new(".")).map_err(failed)?;
    // Copies a killed run never removed. Nothing depends on this succeeding.
    let _ = repo.prune_copies();
    let models = models(&repo).map_err(failed)?;
    Ok(Staged { repo, models })
}

fn models(repo: &Repo) -> io::Result<Vec<StagedModel>> {
    let (models, others): (Vec<StagedFile>, Vec<StagedFile>) = repo
        .staged()?
        .into_iter()
        .partition(|file| is_model(Path::new(&file.path)));
    // A buffer taken away changes its model as much as one written over.
    let deleted = diff(repo, &["--cached", "--diff-filter=D"])?;
    let touched: HashSet<PathBuf> = others
        .into_iter()
        .map(|file| file.path)
        .chain(fields(&deleted).map(str::to_owned))
        .map(PathBuf::from)
        .filter(|path| {
            let extension = path.extension().and_then(|extension| extension.to_str());
            extension.is_some_and(|given| BUFFERS.iter().any(|one| given.eq_ignore_ascii_case(one)))
        })
        .map(fold_case)
        .collect();

    let mut found: Vec<(StagedFile, Vec<PathBuf>)> = models
        .into_iter()
        .map(|file| {
            let names = names(repo, &file);
            (file, names)
        })
        .collect();
    let index = if touched.is_empty() && found.iter().all(|(_, names)| names.is_empty()) {
        // The usual commit, which nothing more has to be asked about.
        Index(HashMap::new())
    } else {
        Index::read(repo)?
    };
    if !touched.is_empty() {
        let staged: HashSet<String> = found.iter().map(|(file, _)| file.path.clone()).collect();
        for file in index.0.values() {
            // One that is a link has no content of its own to check.
            if staged.contains(&file.path) || file.blob.is_empty() {
                continue;
            }
            let names = names(repo, file);
            let mut buffers = names.iter().filter_map(|name| place(&file.path, name));
            if buffers.any(|path| touched.contains(&fold_case(path.into()))) {
                found.push((file.clone(), names));
            }
        }
        found.sort_by(|(a, _), (b, _)| a.path.cmp(&b.path));
    }
    Ok(found
        .into_iter()
        .map(|(file, names)| {
            let buffers = names.iter().map(|name| {
                place(&file.path, name)
                    .and_then(|path| index.file(&path))
                    .ok_or_else(|| name.display().to_string())
            });
            StagedModel {
                buffers: buffers.collect(),
                file,
            }
        })
        .collect())
}

/// The files the staged content of `file` names as its buffers. None for one that
/// can't be read: reading the model says why.
fn names(repo: &Repo, file: &StagedFile) -> Vec<PathBuf> {
    if !is_gltf(Path::new(&file.path)) {
        return Vec::new();
    }
    repo.content(file)
        .map(|content| separate_files(content.path()))
        .unwrap_or_default()
}

/// Where in the repository the model at `model` finds `name`, or `None` when that is
/// outside it.
fn place(model: &str, name: &Path) -> Option<String> {
    let mut folders: Vec<&str> = model.split('/').collect();
    folders.pop();
    for part in name.components() {
        match part {
            Component::Normal(part) => folders.push(part.to_str()?),
            Component::CurDir => {}
            Component::ParentDir => {
                folders.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(folders.join("/"))
}

/// Every file the next commit has, by path. One the index has no content of - a
/// link, a submodule - has no blob.
struct Index(HashMap<PathBuf, StagedFile>);

impl Index {
    fn read(repo: &Repo) -> io::Result<Self> {
        let changed = diff(repo, &[])?;
        let changed: HashSet<&str> = fields(&changed).collect();
        let listed = git(repo, &["ls-files", "--stage"])?;
        // `<mode> <blob> <stage>\t<path>`
        let entries = fields(&listed).filter_map(|entry| {
            let (header, path) = entry.split_once('\t')?;
            let mut header = header.split(' ');
            let regular = header.next()?.starts_with("100");
            let blob = header.next()?;
            let file = StagedFile {
                path: path.to_owned(),
                blob: if regular { blob } else { "" }.to_owned(),
                partially_staged: regular && changed.contains(path),
            };
            Some((fold_case(path.into()), file))
        });
        Ok(Self(entries.collect()))
    }

    /// The file at `path`, or `None` when the commit has none there. What is behind
    /// a link or in a submodule is there to read, and has no blob.
    fn file(&self, path: &str) -> Option<StagedFile> {
        let holds = |at: &Path| self.0.get(&fold_case(at.to_path_buf()));
        let file = Path::new(path).ancestors().find_map(holds)?;
        Some(if file.blob.is_empty() {
            StagedFile {
                path: path.to_owned(),
                ..file.clone()
            }
        } else {
            file.clone()
        })
    }
}

impl StagedModel {
    /// What its content goes by in the results cache: its blob, then each of its
    /// buffers'. `None` when git can't tell one of them from what it was before.
    pub(crate) fn blobs(&self) -> Option<String> {
        let mut blobs = vec![self.file.blob.as_str()];
        for buffer in self.buffers.as_ref().ok()? {
            if buffer.blob.is_empty() {
                return None;
            }
            blobs.push(&buffer.blob);
        }
        Some(blobs.join(" "))
    }

    /// Where to read what is staged of it, or why it can't be read.
    pub(crate) fn content(&self, repo: &Repo) -> Result<Content, String> {
        let buffers = match &self.buffers {
            Ok(buffers) => buffers,
            Err(name) => return Err(k::staged_buffer_missing(name.clone())),
        };
        let content = if buffers.iter().any(|file| file.partially_staged)
            || (self.file.partially_staged && !buffers.is_empty())
        {
            Copies::of(repo, &self.file, buffers).map(Content::Together)
        } else {
            repo.content(&self.file).map(Content::One)
        };
        content.map_err(|error| k::staged_unreadable(error.to_string()))
    }
}

/// Where a staged model is read from. A temporary copy goes when this does.
pub(crate) enum Content {
    /// Its one file, or a copy of what is staged of it.
    One(CheckedPath),
    /// A glTF and its buffers.
    Together(Copies),
}

impl Content {
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::One(file) => file.path(),
            Self::Together(copies) => &copies.model,
        }
    }
}

/// What is staged of a glTF and its buffers, in a temporary folder where each has
/// the place it has in the repository, so that the glTF finds them by the names it
/// gives them.
pub(crate) struct Copies {
    folder: PathBuf,
    model: PathBuf,
}

impl Copies {
    fn of(repo: &Repo, model: &StagedFile, buffers: &[StagedFile]) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        // Beside `asset-rules`' own copies, so that `prune_copies` takes what a
        // killed run leaves here too.
        let folder = repo.common_dir().join("asset-check").join("tmp");
        let folder = folder.join(format!(
            "{}-gltf-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // Owned from here on, so the folder is removed if anything below fails.
        let copies = Self {
            model: folder.join(&model.path),
            folder,
        };
        for file in std::iter::once(model).chain(buffers) {
            let to = copies.folder.join(&file.path);
            if let Some(folder) = to.parent() {
                std::fs::create_dir_all(folder)?;
            }
            std::fs::copy(repo.content(file)?.path(), to)?;
        }
        Ok(copies)
    }
}

impl Drop for Copies {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// The paths `git diff` lists with `args`, a renamed file under both its names.
fn diff(repo: &Repo, args: &[&str]) -> io::Result<String> {
    let mut all = vec!["diff", "--name-only", "--no-renames", "--no-ext-diff"];
    all.extend(args);
    git(repo, &all)
}

/// What `git` answers in `repo`, NUL-separated. It never waits for a lock: inside a
/// hook `git commit` holds the index's.
fn git(repo: &Repo, args: &[&str]) -> io::Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo.root())
        .args(args)
        .arg("-z")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        let problem = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(format!(
            "git {}: {}",
            args.join(" "),
            problem.trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn fields(answer: &str) -> impl Iterator<Item = &str> {
    answer.split('\0').filter(|field| !field.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_is_found_from_its_models_folder() {
        let at = |name: &str| place("Assets/Rocks/rock.gltf", Path::new(name));
        assert_eq!(at("rock.bin").as_deref(), Some("Assets/Rocks/rock.bin"));
        assert_eq!(
            at("./data/a.bin").as_deref(),
            Some("Assets/Rocks/data/a.bin")
        );
        assert_eq!(
            at("../Shared/a.bin").as_deref(),
            Some("Assets/Shared/a.bin")
        );
        assert_eq!(at("../../a.bin").as_deref(), Some("a.bin"));
        assert_eq!(at("../../../a.bin"), None);
        assert_eq!(at("/a.bin"), None);
    }
}
