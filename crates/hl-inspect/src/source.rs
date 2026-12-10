use std::path::Path;

use crate::compose_parser::{find_compose_file, parse_compose_file};
use crate::dockerfile_parser::{find_dockerfile, parse_dockerfile_file};
use crate::env_parser::{apply_env_template, find_env_template, parse_env_template_file};
use crate::error::{InspectError, InspectResult};
use crate::model::InspectedSource;

/// Detects the deployment strategy for a source directory and inspects it.
///
/// Compose files take precedence over a standalone Dockerfile. A discovered
/// environment template contributes its keys to the inspection result.
pub fn inspect_directory(dir: &Path) -> InspectResult<InspectedSource> {
    let mut source = if let Some(compose) = find_compose_file(dir) {
        parse_compose_file(&compose)?
    } else if let Some(dockerfile) = find_dockerfile(dir) {
        parse_dockerfile_file(&dockerfile)?
    } else {
        return Err(InspectError::UnsupportedSource(format!(
            "{} contains neither a Compose file nor a Dockerfile",
            dir.display()
        )));
    };

    if let Some(template) = find_env_template(dir) {
        let variables = parse_env_template_file(&template)?;
        apply_env_template(&mut source, &variables);
    }

    Ok(source)
}
