use crate::domain::{
    config::{identifier, is_revision},
    packages::{Package, valid_name},
    results::CaptureDiagnostic,
    state::Node,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

mod filesystem;
mod graph;
mod selection;
mod snapshot;
mod system;

/// An immutable generation in one logical collection and storage destination.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotReference {
    pub backend: String,
    pub collection: String,
    pub host: String,
    pub snapshot: String,
}

impl SnapshotReference {
    pub fn validate(&self) -> Result<()> {
        identifier(&self.backend)?;
        identifier(&self.collection)?;
        identifier(&self.host)?;
        ensure!(
            is_revision(&self.snapshot),
            "resource source must pin a revision"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResourceSubject {
    Path {
        key: String,
    },
    Package {
        name: String,
    },
    Identity {
        identity_kind: crate::domain::identities::IdentityKind,
        source: u32,
    },
    Service {
        name: String,
    },
    UnitDefinition {
        name: String,
    },
    Mount {
        key: String,
    },
    Requirement {
        name: String,
    },
}

impl ResourceSubject {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Path { key } => {
                let (namespace, relative) = key.split_once('/').unwrap_or_default();
                ensure!(
                    ["home", "system"].contains(&namespace)
                        && !relative.contains('\0')
                        && (relative.is_empty()
                            || relative
                                .split('/')
                                .all(|p| !p.is_empty() && p != "." && p != "..")),
                    "invalid resource path key"
                );
            }
            Self::Package { name } => ensure!(valid_name(name), "invalid resource package name"),
            Self::Identity { source, .. } => {
                ensure!(*source != u32::MAX, "invalid identity resource")
            }
            Self::Service { name } | Self::UnitDefinition { name } => {
                crate::domain::system_state::unit_name(name)?
            }
            Self::Mount { key } => Self::Path { key: key.clone() }.validate()?,
            Self::Requirement { name } => ensure!(
                !name.is_empty() && name.len() <= 4096 && !name.chars().any(char::is_control),
                "invalid recovery requirement"
            ),
        }
        Ok(())
    }
}

/// Logical identity remains stable when the generation or backend changes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceId {
    pub collection: String,
    pub host: String,
    pub subject: ResourceSubject,
}

impl ResourceId {
    pub fn validate(&self) -> Result<()> {
        identifier(&self.collection)?;
        identifier(&self.host)?;
        self.subject.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceReference {
    pub source: SnapshotReference,
    pub subject: ResourceSubject,
}

impl ResourceReference {
    pub fn identity(&self) -> ResourceId {
        ResourceId {
            collection: self.source.collection.clone(),
            host: self.source.host.clone(),
            subject: self.subject.clone(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        self.source.validate()?;
        self.subject.validate()
    }
}

/// Declared recovery strength. Availability still requires provider verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryGuarantee {
    Recorded,
    Reconstructible,
    Independent,
}

/// Installed native/foreign classification alone does not prove package origin.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PackageOrigin {
    Unknown {},
    Repository {
        source: crate::domain::acquisition::RepositoryPackage,
    },
    Archive {
        source: crate::domain::acquisition::ArchivePackage,
    },
    Recipe {
        source: crate::domain::acquisition::RecipePackage,
    },
}

