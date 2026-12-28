//! Dynamic stable image pinning for official container registries.

pub mod policy;
pub mod preset;
pub mod reference;
pub mod registry;
pub mod resolver;
pub mod transport;

pub use policy::{
    ImagePolicy, ImageTrack, PRERELEASE_MARKERS, ROLLING_TAGS, TagCandidate, fallback_reference,
    highest_candidate, parse_candidate,
};
pub use preset::{
    INIT_PERMS_IMAGE_KEY, PresetResolution, fallback_service_image, load_resolved_images,
    preset_policies, resolve_init_perms_image, resolve_preset, resolved_images_path,
    write_resolved_images,
};
pub use reference::{ImageRef, Registry};
pub use registry::{
    RegistryResponseError, TagEntry, manifest_request, parse_manifest_digest, parse_tags,
    tags_request,
};
pub use resolver::{ImageResolver, ResolveError, ResolvedImage};
pub use transport::{
    CurlTransport, HttpRequest, HttpResponse, RegistryTransport, TransportError,
    parse_curl_response,
};
