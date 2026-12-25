//! Compose rendering, Docker Compose lifecycle, and Docker Engine metrics.

pub mod bind_mounts;
pub mod cloudflared;
pub mod compose_runner;
pub mod engine;
pub mod error;
pub mod plan;
pub mod render;

pub use bind_mounts::{BindSource, bind_sources, ensure_bind_mount_dirs, missing_bind_dirs};
pub use cloudflared::{
    core_cloudflared_command, core_cloudflared_container_name, core_cloudflared_restart_command,
    core_ingress_compose_path,
};
pub use compose_runner::{ComposeAction, ComposeInvocation, invocation_for_stack, run_compose};
pub use engine::{ContainerMetrics, DockerEngine, cpu_percent};
pub use error::{DockerError, DockerResult};
pub use plan::{StackPlan, plan_stack, plan_stacks};
pub use render::yaml::{
    PROXY_NETWORK, env_file_path, host_path, override_file_path, source_compose_file,
    standalone_file_path,
};
pub use render::{
    ComposeArtifact, ComposeStrategy, choose_strategy, render_compose, render_compose_yaml,
    write_stack_compose,
};
