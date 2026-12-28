//! Upstream repository inspection, environment discovery, and preset catalog.

pub mod compose_parser;
pub mod compose_scanner;
pub mod dockerfile_parser;
pub mod env_plan;
pub mod env_parser;
pub mod error;
pub mod model;
pub mod pinning;
pub mod presets;
pub mod source;

pub use compose_parser::{
    COMPOSE_FILENAMES, find_compose_file, parse_compose_file, parse_compose_str,
};
pub use env_plan::{preset_database_service, stack_env_plan, stack_services};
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
pub use pinning::{
    CurlTransport, HttpRequest, HttpResponse, ImagePolicy, ImageRef, ImageResolver, ImageTrack,
    Registry, RegistryTransport, ResolveError, ResolvedImage, TransportError, resolve_preset,
};
pub use presets::{
    GENERATED_PASSWORD_LENGTH, MIN_RECOMMENDED_SECRET_LENGTH, Preset, PresetCatalogEntry,
    PresetEnvTemplate, PresetPath, PresetSecretSpec, PresetVolume, SAFE_PASSWORD_ALPHABET,
    builtin_preset_catalog, builtin_presets, find_preset, find_preset_entry, format_preset_list,
    generate_preset_password, generate_safe_password, load_all_presets, load_custom_presets,
    preset_catalog, secret_strength_warning,
};
pub use source::inspect_directory;
