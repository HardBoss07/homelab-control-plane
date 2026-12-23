//! Read-only ingress and Cloudflare DNS planning shared by CLI and web.

mod dns;
mod ingress;

pub use dns::{
    DnsChangePlan, DnsPlan, DnsPlanSource, plan_dns, plan_dns_with_source, prepare_dns_plan,
};
pub use ingress::{IngressPlan, plan_ingress_diff};
