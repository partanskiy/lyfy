use crate::Context;
use crate::domain::config::Config;
use crate::domain::plan::{Change, Plan, Receipt};
use crate::domain::state::{Content, Node, Tree, digest};
use crate::infrastructure::filesystem::Root;
use crate::infrastructure::pacman;
use crate::infrastructure::store::read_json;
use crate::services::files::observe_like;
use anyhow::{Result, ensure};
use std::{collections::BTreeSet, path::PathBuf};

mod identities;
mod package_actions;
mod package_files;
mod receipts;
mod selection;
pub use receipts::{read_receipts, record_receipts, validate_receipt};

pub fn receipt_path(config: &Config) -> PathBuf {
    let context = format!(
        "{}\n{}\n{}",
        config.root.display(),
        config.home_dir.display(),
        config.host
    );
    config
        .state_dir
        .join("receipts")
        .join(format!("{}.json", digest(context.as_bytes())))
}

/// Explicitly selected parent scopes may satisfy a child's creation boundary.
pub fn connect(plans: &mut [&mut Plan]) {
    package_actions::connect(plans);
    crate::services::system::connect(plans);
    let effects: std::collections::BTreeMap<_, _> = plans
        .iter()
        .flat_map(|plan| {
            plan.changes
                .iter()
                .filter(|c| c.conflict.is_none())
                .filter_map(|c| {
                    c.after
                        .as_ref()
                        .filter(|node| node.directory())
                        .map(|node| (c.key.clone(), node.clone()))
                })
        })
        .collect();
    for plan in plans {
        for guard in &mut plan.guards {
            if let Some(expected) = effects.get(&guard.key) {
                guard.expected = expected.materialized();
                if crate::infrastructure::filesystem::current_uid() != 0
                    && expected.mode & 0o200 == 0
                {
                    plan.dependencies.push(crate::domain::plan::RequiredDependency {
                        key: format!("privilege:{}", guard.key), reason: "a selected parent becomes read-only before nested collection writes; root execution is required".into(),
                        satisfied: false, package: None });
                }
            }
        }
        for dependency in &mut plan.dependencies {
            if let Some(expected) = effects.get(&dependency.key) {
                dependency.satisfied = true;
                if let Some(guard) = plan.guards.iter_mut().find(|g| g.key == dependency.key) {
                    guard.expected = expected.clone();
                } else {
                    plan.guards.push(crate::domain::plan::Guard {
                        key: dependency.key.clone(),
                        expected: expected.clone(),
                    });
                }
            }
        }
    }
}

pub fn build(context: &Context) -> Result<Plan> {
    let scoped = crate::services::packages::file_scope(&context.config)?;
    let config = &scoped;
    let store = &context.repository;
    let id = if config.snapshot == "latest" {
        store.head(&config.host)?
    } else {
        config.snapshot.clone()
    };
    let (snapshot, tree) = store.effective(&config.host, &id)?;
    ensure!(
        snapshot.diagnostics.is_empty(),
        "snapshot has incomplete capture; save a complete generation before apply"
    );
    let root = Root::open(&config.root)?;
    let receipt_file = receipt_path(config);
    let mut previous: Tree = if receipt_file.try_exists()? {
        let receipt: Receipt = read_json(&receipt_file)?;
        ensure!(
            receipt.root == config.root
                && receipt.home_dir == config.home_dir
                && receipt.host == config.host,
            "receipt context mismatch"
        );
        receipt.tree
    } else {
        Tree::new()
    };
    for receipt in context.restore_receipts.values() {
        validate_receipt(config, receipt)?;
        previous.retain(|key, _| {
            !(key.starts_with("home/")
                && config
                    .path_for_key(key)
                    .is_ok_and(|p| config.managed(&p) && config.path_selected(&p)))
        });
        previous.extend(
            receipt
                .tree
                .iter()
                .filter(|(key, node)| {
                    key.starts_with("home/")
                        && node.owner.is_none()
                        && config
                            .path_for_key(key)
                            .is_ok_and(|p| config.managed(&p) && config.path_selected(&p))
                })
                .map(|(k, n)| (k.clone(), n.clone())),
        );
    }
    let mut available = tree;
    let mut deleted = store.tombstones(&config.host, &id)?;
    let mut unit_dependencies = crate::services::system::plan_units(
        config,
        &root,
        snapshot.system_state.as_ref(),
        &mut available,
        &mut deleted,
    )?;
    let mut keys: BTreeSet<String> = available.keys().cloned().collect();
    keys.extend(deleted);
    unit_dependencies.extend(crate::services::system::path_dependencies(
        config,
        &root,
        snapshot.system_state.as_ref(),
        &available,
        &previous,
        &keys,
    )?);
    selection::validate_request(
        config,
        &keys,
        snapshot.packages.as_deref(),
        snapshot.system_state.as_ref(),
    )?;
    keys.retain(|key| {
        crate::services::system::unit_path_selected(
            config,
            snapshot.system_state.as_ref(),
            key,
            available.get(key).or_else(|| previous.get(key)),
        ) && config.path_for_key(key).is_ok_and(|p| {
            config.managed(&p)
                && (config.path_selected(&p)
                    || crate::services::system::unit_path_requested(
                        config,
                        snapshot.system_state.as_ref(),
                        key,
                        available.get(key).or_else(|| previous.get(key)),
                    ))
        })
    });
    let identity_plan = identities::map(
        config,
        &root,
        &mut available,
        &keys,
        snapshot.system_state.as_ref(),
    )?;
    let mut desired = Tree::new();
    for (key, node) in &available {
        let path = config.path_for_key(key)?;
        ensure!(config.key(&path)? == *key, "noncanonical target namespace");
        if keys.contains(key) {
            if let Content::File { sha256 } = &node.content {
                let size = store.object_file(sha256)?.metadata()?.len();
                ensure!(
                    config.max_file_bytes == 0 || size <= config.max_file_bytes,
                    "object exceeds max_file_bytes"
                );
            }
            desired.insert(key.clone(), node.clone());
        }
    }
