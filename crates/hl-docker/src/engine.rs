use std::collections::HashMap;

use bollard::Docker;
use bollard::container::{ListContainersOptions, LogOutput, LogsOptions, Stats, StatsOptions};
use bollard::models::ContainerInspectResponse;
use bollard::network::{CreateNetworkOptions, ListNetworksOptions};
use futures_util::StreamExt;

use crate::error::DockerResult;
use crate::render::yaml::PROXY_NETWORK;

/// Point-in-time container health and resource metrics.
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerMetrics {
    pub id: String,
    pub name: String,
    pub status: String,
    pub health: Option<String>,
    pub image: Option<String>,
    pub image_digest: Option<String>,
    pub started_at: Option<String>,
    pub exit_code: Option<i64>,
    pub cpu_percent: f64,
    pub memory_bytes: u64,
}

/// Docker Engine client used for network setup, health, metrics, and log streaming.
#[derive(Debug, Clone)]
pub struct DockerEngine {
    docker: Docker,
}

impl DockerEngine {
    /// Connects to the local Docker Engine using default socket discovery.
    pub fn connect_local() -> DockerResult<Self> {
        Ok(Self {
            docker: Docker::connect_with_local_defaults()?,
        })
    }

    /// Wraps an existing Docker client, primarily for injection in tests.
    #[must_use]
    pub fn from_client(docker: Docker) -> Self {
        Self { docker }
    }

    /// Returns the wrapped Docker client.
    #[must_use]
    pub fn client(&self) -> &Docker {
        &self.docker
    }

    /// Ensures the shared external network exists before stacks attach to it.
    ///
    /// Returns the created network ID when a new network was created, or
    /// `None` when the network already existed.
    pub async fn ensure_proxy_network(&self, name: &str) -> DockerResult<Option<String>> {
        if self.network_exists(name).await? {
            return Ok(None);
        }

        let options = CreateNetworkOptions::<String> {
            name: name.to_owned(),
            driver: "bridge".to_owned(),
            check_duplicate: true,
            ..Default::default()
        };
        let created = self.docker.create_network(options).await?;
        Ok(Some(created.id))
    }

    /// Ensures the default `proxy-net` network exists.
    pub async fn ensure_default_proxy_network(&self) -> DockerResult<Option<String>> {
        self.ensure_proxy_network(PROXY_NETWORK).await
    }

    async fn network_exists(&self, name: &str) -> DockerResult<bool> {
        let options = ListNetworksOptions::<String> {
            filters: HashMap::from([("name".to_owned(), vec![name.to_owned()])]),
        };
        let networks = self.docker.list_networks(Some(options)).await?;
        Ok(networks
            .iter()
            .any(|network| network.name.as_deref() == Some(name)))
    }

    /// Lists containers for a Compose project with health, digest, CPU, and memory metrics.
    pub async fn stack_metrics(&self, project: &str) -> DockerResult<Vec<ContainerMetrics>> {
        let options = ListContainersOptions::<String> {
            all: true,
            filters: HashMap::from([(
                "label".to_owned(),
                vec![format!("com.docker.compose.project={project}")],
            )]),
            ..Default::default()
        };

        let containers = self.docker.list_containers(Some(options)).await?;
        let mut metrics = Vec::new();
        for summary in containers {
            let Some(id) = summary.id.clone() else {
                continue;
            };
            let inspect = self.docker.inspect_container(&id, None).await?;
            metrics.push(self.metrics_for(&id, &summary, &inspect).await?);
        }
        Ok(metrics)
    }

    async fn metrics_for(
        &self,
        id: &str,
        summary: &bollard::models::ContainerSummary,
        inspect: &ContainerInspectResponse,
    ) -> DockerResult<ContainerMetrics> {
        let state = inspect.state.clone().unwrap_or_default();
        let name = summary
            .names
            .as_ref()
            .and_then(|names| names.first())
            .map(|name| name.trim_start_matches('/').to_owned())
            .or_else(|| inspect.name.clone())
            .unwrap_or_default();
        let image = summary.image.clone().or_else(|| inspect.image.clone());
        let image_digest = match image.as_deref() {
            Some(reference) => self.image_digest(reference).await.unwrap_or(None),
            None => None,
        };
        let stats = if state.running == Some(true) {
            self.first_stats(id).await.unwrap_or(None)
        } else {
            None
        };

        Ok(ContainerMetrics {
            id: id.to_owned(),
            name,
            status: state
                .status
                .map(|status| status.to_string())
                .unwrap_or_default(),
            health: state
                .health
                .and_then(|health| health.status)
                .map(|status| status.to_string()),
            image,
            image_digest,
            started_at: state.started_at,
            exit_code: state.exit_code,
            cpu_percent: stats.as_ref().map(cpu_percent).unwrap_or(0.0),
            memory_bytes: stats
                .as_ref()
                .and_then(|stats| stats.memory_stats.usage)
                .unwrap_or(0),
        })
    }

    async fn image_digest(&self, reference: &str) -> DockerResult<Option<String>> {
        let image = self.docker.inspect_image(reference).await?;
        Ok(image
            .repo_digests
            .and_then(|digests| digests.into_iter().next()))
    }

    async fn first_stats(&self, id: &str) -> DockerResult<Option<Stats>> {
        let options = StatsOptions {
            stream: false,
            one_shot: true,
        };
        let mut stream = self.docker.stats(id, Some(options));
        match stream.next().await {
            Some(Ok(stats)) => Ok(Some(stats)),
            Some(Err(error)) => Err(error.into()),
            None => Ok(None),
        }
    }

    /// Streams container stdout and stderr for `hl-log`, `hl-tui`, and `hl-mcp`.
    pub fn log_stream(
        &self,
        container: &str,
        follow: bool,
    ) -> impl futures_util::Stream<Item = Result<LogOutput, bollard::errors::Error>> + '_ {
        let options = LogsOptions::<String> {
            follow,
            stdout: true,
            stderr: true,
            ..Default::default()
        };
        self.docker.logs(container, Some(options))
    }
}

/// Computes container CPU percentage from two consecutive Docker stats samples.
#[must_use]
pub fn cpu_percent(stats: &Stats) -> f64 {
    let cpu_delta = stats.cpu_stats.cpu_usage.total_usage as f64
        - stats.precpu_stats.cpu_usage.total_usage as f64;
    let Some(system_now) = stats.cpu_stats.system_cpu_usage else {
        return 0.0;
    };
    let Some(system_before) = stats.precpu_stats.system_cpu_usage else {
        return 0.0;
    };
    let system_delta = system_now as f64 - system_before as f64;
    if cpu_delta <= 0.0 || system_delta <= 0.0 {
        return 0.0;
    }
    let cpus = stats.cpu_stats.online_cpus.unwrap_or(1) as f64;
    (cpu_delta / system_delta * cpus * 100.0).max(0.0)
}
