//! Incremental migration candidate. See the contract inventory for pending callers.
pub mod acp;
pub mod assets;
pub mod cli;
pub mod config;
// A copy of the shared Core contract that another plan keeps in step, so its
// content is not trimmed here. The Hub's own unattended `claude -p` taker was
// its main user and is gone (the picker of Many Iris takes work now); only
// `conflicting_auth_name` is still called (config/headless_billing.rs).
#[allow(dead_code)]
mod core_claude_launch;
macro_rules! embedded_manifest {
    ($id:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/provider/manifests/",
            $id,
            ".json"
        ))
    };
}
mod core_provider_contract;
mod core_provider_launch;
mod core_provider_session;
mod core_provider_usage;
pub mod process;
pub mod proto;

pub mod asset_contract;
pub mod windows_resource;

pub mod hub;

pub mod terminal;

pub mod update;

pub mod approval;
pub mod storage;

pub mod application;
pub mod files;
pub mod launcher;
pub mod orchestration;
pub mod profile;
pub mod routine;

pub mod logging;
pub mod notify;
pub mod wrapper;
