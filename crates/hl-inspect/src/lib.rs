//! Upstream repository inspection, environment discovery, and preset catalog.

pub mod compose_parser;
pub mod compose_scanner;
pub mod dockerfile_parser;
pub mod env_parser;
pub mod error;
pub mod model;
pub mod presets;
pub mod source;

pub use compose_parser::{find_compose_file, parse_compose_file, parse_compose_str};
pub use compose_scanner::{
    DEFAULT_SECRET_BYTES, SecretReference, generate_secret, scan_compose_secrets,
};
pub use dockerfile_parser::{
    exposed_ports, find_dockerfile, parse_dockerfile_file, parse_dockerfile_str, parse_user,
};
pub use env_parser::{
    EnvVariable, EnvVariableClass, apply_env_template, classify_key, find_env_template,
    parse_env_template_file, parse_env_template_str,
};
pub use error::{InspectError, InspectResult};
pub use model::{ContainerUser, DatabaseEngine, InspectedSource, ServiceInfo, SourceStrategy};
pub use presets::{
    Preset, PresetEnvTemplate, PresetVolume, builtin_presets, find_preset, load_all_presets,
    load_custom_presets,
};
pub use source::inspect_directory;
