use crate::Context;
use crate::domain::{
    observation::Observation,
    results::CaptureDiagnostic,
    state::{Content, Tree},
};
use crate::services::files::observe;
use anyhow::{Context as _, Result};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;
mod package_files;

pub struct Captured {
    pub tree: Tree,
    pub system_state: Option<crate::domain::system_state::SystemState>,
    pub diagnostics: Vec<CaptureDiagnostic>,
    pub inventory: Option<crate::domain::packages::PackageCapture>,
    pub deletions: std::collections::BTreeSet<String>,
}

impl Captured {
    fn issue(&mut self, path: &Path, error: impl std::fmt::Display) {
        self.diagnostics.push(CaptureDiagnostic {
            path: path.to_string_lossy().into(),
            detail: error.to_string(),
        });
    }
}

pub fn scan(
    context: &Context,
    persist: bool,
    observer: &mut dyn FnMut(Observation<'_>),
) -> Result<Captured> {
    let scoped = crate::services::packages::file_scope(&context.config)?;
    let config = &scoped;
    let store = &context.repository;
    crate::services::applications::begin(context)?;
    let topology = crate::services::external::begin(context)?;
    let root = crate::services::external::source(context, &topology)?;
    for mount in config
        .mounts
        .iter()
        .filter(|m| m.properties_only && config.include == vec![m.path.clone()])
    {
        anyhow::ensure!(
            root.metadata(&config.logical(&mount.path)?)?
                .is_some_and(|s| s.st_mode & libc::S_IFMT == libc::S_IFDIR),
            "properties_only requires an existing directory"
        );
    }
    let package_files = package_files::index(context, config)?;
    let initial_packages = package_files.as_ref().map(|i| i.packages.clone());
    let mut omitted = std::collections::BTreeSet::new();
    let mut captured = Captured {
        tree: Tree::new(),
        system_state: None,
        diagnostics: vec![],
        inventory: None,
        deletions: Default::default(),
    };
    observer(Observation::SaveStage("capturing files"));
    let project = crate::services::projects::boundary(config);
    for value in &config.include {
        let logical = config.logical(value)?;
        if config.excluded(&logical) {
            continue;
        }
        match root.metadata(&logical) {
            Ok(None) => continue,
            Err(error) => {
                captured.issue(&logical, error);
                continue;
            }
            Ok(Some(_)) => {}
        }
        let physical = config.physical(&logical);
        let mut unknown_projects = Vec::new();
        let walker = WalkDir::new(&physical)
            .follow_links(false)
            .follow_root_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| {
                if entry.path().strip_prefix(&config.root).is_ok_and(|p| {
                    crate::services::external::connection_only(config, &Path::new("/").join(p))
                }) {
                    return false;
                }
                if entry
                    .path()
                    .strip_prefix(&config.root)
                    .is_ok_and(|p| config.excluded(&Path::new("/").join(p)))
                {
                    return false;
                }
                if entry.file_name() == ".git" {
                    if project
                        .as_ref()
                        .is_none_or(|p| entry.path() != config.physical(p).join(".git"))
                    {
                        unknown_projects.push(entry.path().parent().unwrap().to_path_buf());
                    }
                    return false;
                }
                entry
                    .path()
                    .strip_prefix(&config.root)
                    .is_ok_and(|p| !config.excluded(&Path::new("/").join(p)))
            });
        for entry in walker {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    let path = error
                        .path()
                        .and_then(|p| p.strip_prefix(&config.root).ok())
                        .map(|p| Path::new("/").join(p))
                        .unwrap_or_else(|| logical.clone());
                    captured.issue(&path, error);
                    continue;
                }
            };
            let path = Path::new("/").join(entry.path().strip_prefix(&config.root)?);
            let observed = (|| -> Result<_> {
                let key = config.key(&path)?;
                if captured.tree.contains_key(&key) {
                    return Ok(None);
                }
                crate::services::applications::check_unclassified(config, &root, &path)?;
                let (node, file) =
                    observe(config, &root, &path)?.context("file disappeared during save")?;
                crate::services::generated::verify(context, &node)?;
                let provided = package_files::candidate(
                    &package_files,
                    &root,
                    &path,
                    &node,
                    &config.package_file_policy,
                )?
                .is_some();
                if provided {
                    omitted.insert(key.clone());
                }
                if let Some(mut file) = file.filter(|_| persist && !provided) {
                    let Content::File { sha256 } = &node.content else {
                        unreachable!()
                    };
                    store.put_file(sha256, &mut file)?;
                }
                Ok(Some((key, node)))
            })();
            match observed {
                Ok(Some((key, node))) => {
                    captured.tree.insert(key, node);
                }
                Ok(None) => {}
                Err(error) => captured.issue(&path, error),
            }
            observer(Observation::SaveProgress {
                entries: captured.tree.len(),
            });
        }
        for path in unknown_projects {
            captured.issue(
                &Path::new("/").join(path.strip_prefix(&config.root)?),
                "unclassified Git project; configure a nested git_project mount",
