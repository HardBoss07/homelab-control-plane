//! Compose rendering, Docker Compose lifecycle, and Docker Engine metrics.

pub mod compose_runner;
pub mod engine;
pub mod error;
pub mod render;

pub use compose_runner::{ComposeAction, ComposeInvocation, invocation_for_stack, run_compose};
pub use engine::{ContainerMetrics, DockerEngine, cpu_percent};
pub use error::{DockerError, DockerResult};
pub use render::yaml::{
    PROXY_NETWORK, env_file_path, host_path, override_file_path, source_compose_file,
    standalone_file_path,
};
pub use render::{
    ComposeArtifact, ComposeStrategy, choose_strategy, render_compose, render_compose_yaml,
    write_stack_compose,
};
