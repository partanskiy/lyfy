use crate::Context;
use crate::domain::{
    config::Config,
    plan::RequiredDependency,
    state::{Content, Tree},
    system_state::{
        ServiceEnablement, ServiceRecord, SystemResourceRequest, SystemState, UnitDefinition,
    },
};
use crate::infrastructure::filesystem::{Root, hash_file};
use crate::services::files::observe;
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

fn links(config: &Config, root: &Root, name: &str) -> Result<Tree> {
    let mut pending = vec![(PathBuf::from("/etc/systemd/system"), 0)];
    let mut result = BTreeMap::new();
    while let Some((directory, depth)) = pending.pop() {
        if root.metadata(&directory)?.is_none() {
            continue;
        }
        for entry in root.entries(&directory)? {
            let path = directory.join(entry);
            let Some(stat) = root.metadata(&path)? else {
                anyhow::bail!("unit link disappeared");
            };
            if stat.st_mode & libc::S_IFMT == libc::S_IFDIR && depth < 2 {
                pending.push((path, depth + 1));
            } else if stat.st_mode & libc::S_IFMT == libc::S_IFLNK {
                let target = root.read_link(&path)?;
                if path.file_name().is_some_and(|n| n == name)
                    || Path::new(&target).file_name().is_some_and(|n| n == name)
                {
                    let (node, _) = observe(config, root, &path)?
                        .ok_or_else(|| anyhow::anyhow!("unit link disappeared"))?;
                    result.insert(config.key(&path)?, node);
                }
            }
        }
    }
    Ok(result)
}

pub fn capture_units(context: &Context, root: &Root, tree: &Tree) -> Result<Vec<ServiceRecord>> {
    let config = &context.config;
    let mut result = Vec::new();
    let mut owners = BTreeMap::new();
    if context.package_baselines
        && config
            .system_resources
            .iter()
            .any(|r| matches!(r, SystemResourceRequest::Service { .. }))
    {
        let database = crate::infrastructure::pacman::Database::open(config)?;
        for package in database.inventory()? {
            for path in database.file_paths(&package.name)? {
                if path.starts_with("/usr/lib/systemd/system/")
                    || path.starts_with("/etc/systemd/system/")
                {
                    ensure!(
                        owners.insert(path, package.clone()).is_none(),
                        "ambiguous package ownership for a unit definition"
                    );
                }
            }
        }
    }
    for request in &config.system_resources {
        let SystemResourceRequest::Service { name } = request else {
            continue;
        };
        let links = links(config, root, name)?;
        let masked = links.iter().any(|(key, n)| {
            key == &format!("system/etc/systemd/system/{name}")
                && matches!(&n.content, Content::Symlink { target } if target == "/dev/null")
        });
        let enabled = links
            .keys()
            .any(|k| k.contains(".wants/") || k.contains(".requires/") || k.contains(".upholds/"));
        let enablement = if masked {
            ServiceEnablement::Masked
        } else if enabled {
            ServiceEnablement::Enabled
        } else {
            ServiceEnablement::Disabled
        };
        let mut definition = None;
        let template = name.split_once('@').and_then(|(prefix, instance)| {
            instance
                .rsplit_once('.')
                .filter(|(instance, _)| !instance.is_empty())
                .map(|(_, kind)| format!("{prefix}@.{kind}"))
        });
        let mut candidates = vec![name.clone()];
        if let Some(template) = template {
            candidates.push(template);
        }
        for candidate in candidates {
            for directory in ["/etc/systemd/system", "/usr/lib/systemd/system"] {
                let path = Path::new(directory).join(&candidate);
                let Some(stat) = root.metadata(&path)? else {
                    continue;
                };
                if stat.st_mode & libc::S_IFMT == libc::S_IFLNK {
                    ensure!(
                        root.read_link(&path)? == "/dev/null" && masked,
                        "linked/aliased unit definitions require an explicit concrete unit resource: {name}"
                    );
                    continue;
                }
                ensure!(
                    stat.st_mode & libc::S_IFMT == libc::S_IFREG,
                    "unsupported service definition"
                );
                let key = config.key(&path)?;
                definition = Some(UnitDefinition {
                    sha256: hash_file(&mut root.open_content(&path)?, config.max_file_bytes)?,
                    package: tree
                        .get(&key)
                        .and_then(|n| n.package())
                        .cloned()
                        .or_else(|| owners.get(path.to_str()?).cloned()),
                    key,
                });
                break;
            }
            if definition.is_some() {
                break;
            }
        }
        ensure!(
            masked || definition.is_some(),
            "requested system service has no concrete definition: {name}"
        );
        result.push(ServiceRecord {
            name: name.clone(),
            enablement,
            definition,
            links,
        });
    }
    result.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(result)
}

