use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Deployment strategy detected from the inspected upstream source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceStrategy {
    /// Repository ships a `docker-compose.yml` or `compose.yaml` file.
    ComposeRepo,
    /// Repository ships a `Dockerfile` without a Compose file.
    DockerfileRepo,
    /// Vendored image or built-in/custom preset without a Git repository.
    PresetImage,
}

/// Database engine detected from a container image reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DatabaseEngine {
    Postgres,
    Mysql,
    Mariadb,
    Redis,
}

impl DatabaseEngine {
    /// Infers a database engine from an image reference such as `postgres:16`.
    #[must_use]
    pub fn from_image(image: &str) -> Option<Self> {
        let repository = image.split('@').next().unwrap_or(image);
        let last_segment = repository.rsplit('/').next().unwrap_or(repository);
        let name = last_segment.split(':').next().unwrap_or(last_segment);

        if name.starts_with("postgres") {
            Some(Self::Postgres)
        } else if name.starts_with("mariadb") {
            Some(Self::Mariadb)
        } else if name.starts_with("mysql") {
            Some(Self::Mysql)
        } else if name.starts_with("redis") {
            Some(Self::Redis)
        } else {
            None
        }
    }
}

/// Numeric container user discovered from a Dockerfile `USER` directive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerUser {
    pub uid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<u32>,
}

/// Container service discovered in an upstream Compose file or preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<u16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volume_targets: Vec<String>,
    /// Volume sources such as named volumes or host bind paths.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volume_sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<DatabaseEngine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<ContainerUser>,
}

impl ServiceInfo {
    /// Builds a service descriptor and infers its database engine from the image.
    #[must_use]
    pub fn new(name: impl Into<String>, image: Option<String>) -> Self {
        let database = image.as_deref().and_then(DatabaseEngine::from_image);
        Self {
            name: name.into(),
            image,
            ports: Vec::new(),
            volume_targets: Vec::new(),
            volume_sources: Vec::new(),
            database,
            user: None,
        }
    }
}

/// Aggregate inspection result for a Git repository or vendored preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InspectedSource {
    pub strategy: SourceStrategy,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<ServiceInfo>,
    /// Environment keys required by the source, in sorted order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_keys: Vec<String>,
}

impl InspectedSource {
    /// Creates an empty inspection result for the detected strategy.
    #[must_use]
    pub fn new(strategy: SourceStrategy) -> Self {
        Self {
            strategy,
            services: Vec::new(),
            env_keys: Vec::new(),
        }
    }

    /// Collects every exposed port across all discovered services.
    #[must_use]
    pub fn all_ports(&self) -> Vec<u16> {
        let ports: BTreeSet<u16> = self
            .services
            .iter()
            .flat_map(|service| service.ports.iter().copied())
            .collect();
        ports.into_iter().collect()
    }

    /// Returns services whose image resolves to a supported database engine.
    #[must_use]
    pub fn database_services(&self) -> Vec<&ServiceInfo> {
        self.services
            .iter()
            .filter(|service| service.database.is_some())
            .collect()
    }

    /// Returns the set of database engines present in the source.
    #[must_use]
    pub fn database_engines(&self) -> Vec<DatabaseEngine> {
        let mut engines: Vec<DatabaseEngine> = self
            .services
            .iter()
            .filter_map(|service| service.database)
            .collect();
        engines.sort();
        engines.dedup();
        engines
    }

    /// Records a required environment key, ignoring duplicates.
    pub fn add_env_key(&mut self, key: impl Into<String>) {
        let key = key.into();
        if !key.is_empty() && !self.env_keys.contains(&key) {
            self.env_keys.push(key);
        }
    }
}
