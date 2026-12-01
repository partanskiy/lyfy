use crate::Context;
use crate::domain::{
    config::Config,
    mounts::{ExternalMount, MountRecovery},
    plan::{Plan, RequiredDependency},
    state::Tree,
};
use crate::infrastructure::{
    filesystem::Root,
    mounts::{Entry, Table},
};
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
mod ancestry;
pub use ancestry::publication;

pub struct CaptureGuard {
    table: BTreeMap<PathBuf, Entry>,
    boundary: Option<(PathBuf, ExternalMount)>,
    descriptors: Vec<(PathBuf, Option<u64>)>,
    source_mounts: BTreeMap<String, ExternalMount>,
}

fn relevant(config: &Config, table: &Table) -> Result<BTreeMap<PathBuf, Entry>> {
    let roots: Vec<_> = config
        .include
        .iter()
        .map(|p| config.logical(p))
        .collect::<Result<_>>()?;
    Ok(table
        .entries
        .iter()
        .filter(|(p, _)| {
            !config.excluded(p) && roots.iter().any(|r| r.starts_with(p) || p.starts_with(r))
        })
        .map(|(p, e)| (p.clone(), e.clone()))
        .collect())
}

fn unknown(config: &Config, table: &Table, selected: bool) -> Result<()> {
    for point in table.entries.keys() {
        if point == Path::new("/") {
            continue;
        }
        if config.managed(point) && (!selected || config.path_selected(point)) {
            ensure!(
                config
                    .mounts
                    .iter()
                    .any(|m| m.external.is_some()
                        && config.logical(&m.path).is_ok_and(|p| &p == point)),
                "unclassified filesystem mount boundary: {}; configure an external mount or exclude it",
                point.display()
            );
        }
    }
    Ok(())
}

pub fn begin(context: &Context) -> Result<CaptureGuard> {
    let config = &context.config;
    let table = Table::read(&config.root)?;
    unknown(config, &table, false)?;
    if context.repository.has_head(&config.host)? {
        let (_, previous) = context
            .repository
            .effective(&config.host, &context.repository.head(&config.host)?)?;
        for (key, node) in &previous {
            if node.mount.is_some() && config.path_for_key(key).is_ok_and(|p| config.managed(&p)) {
                ensure!(
                    config.mounts.iter().any(|m| m.external.is_some()
                        && config
                            .logical(&m.path)
                            .is_ok_and(|p| config.key(&p).is_ok_and(|k| k == *key))),
                    "saved external boundary requires an explicit policy; use a new collection for local reclassification"
                );
            }
        }
    }
    let mut boundary = None;
    if let Some((mount, policy)) = config.mounts.iter().find_map(|m| {
        m.external
            .as_ref()
            .filter(|_| config.include == vec![m.path.clone()])
            .map(|p| (m, p))
    }) {
        let path = config.logical(&mount.path)?;
        let current = table.entries.get(&path).ok_or_else(|| {
            anyhow::anyhow!(
                "external mount is disconnected; no observations or deletions were published: {}",
                path.display()
            )
        })?;
        let previous = if context.repository.has_head(&config.host)? {
            context
                .repository
                .effective(&config.host, &context.repository.head(&config.host)?)?
                .1
                .get(&config.key(&path)?)
                .and_then(|n| n.mount.as_ref())
                .map(|m| (**m).clone())
        } else {
            None
        };
        let identity_file = policy
            .identity_file
            .clone()
            .or_else(|| previous.as_ref().and_then(|m| m.identity_file.clone()));
        let identity = identity(config, &path, current, identity_file.as_deref())?;
        let expected = policy
            .expected
            .as_ref()
            .or(previous.as_ref().map(|m| &m.identity));
        ensure!(
            expected.is_none_or(|e| e.equivalent(&identity)),
            "external mount identity changed; explicitly review expected identity before adopting a replacement; observed={}",
            serde_json::to_string(&identity)?
        );
        boundary = Some((
            path,
            ExternalMount {
                identity,
                recovery: policy.recovery,
                identity_file,
            },
        ));
    }
    Ok(CaptureGuard {
        source_mounts: ancestry::capture(context, &table)?,
        table: relevant(config, &table)?,
        boundary,
        descriptors: table
            .descriptor_boundaries(
                &config
                    .include
                    .iter()
                    .map(|p| config.logical(p))
                    .collect::<Result<Vec<_>>>()?,
            )
            .into_iter()
            .filter(|(p, _)| !config.excluded(p))
            .collect(),
    })
}

pub fn connection_only(config: &Config, path: &Path) -> bool {
    config.mounts.iter().any(|m| {
        m.external
            .as_ref()
            .is_some_and(|p| p.recovery == MountRecovery::Connection)
            && config.include == vec![m.path.clone()]
            && config
                .logical(&m.path)
                .is_ok_and(|root| path != root && path.starts_with(root))
    })
}

pub fn finish(
    context: &Context,
    guard: &CaptureGuard,
    tree: &mut Tree,
) -> Result<BTreeMap<String, ExternalMount>> {
    let table = Table::read(&context.config.root)?;
    ancestry::check(context, &table, &guard.source_mounts)?;
    ensure!(
        guard.table == relevant(&context.config, &table)?,
        "mount topology changed during capture; no generation was published"
    );
    if let Some((path, mount)) = &guard.boundary {
        let current = table
            .entries
            .get(path)
            .ok_or_else(|| anyhow::anyhow!("source mount disappeared"))?;
        ensure!(
            identity(
                &context.config,
                path,
                current,
                mount.identity_file.as_deref()
            )?
            .equivalent(&mount.identity),
            "source volume marker changed during capture"
        );
        tree.get_mut(&context.config.key(path)?)
            .ok_or_else(|| anyhow::anyhow!("external mount root was not captured"))?
            .mount = Some(Box::new(mount.clone()));
    }
    Ok(guard.source_mounts.clone())
}

