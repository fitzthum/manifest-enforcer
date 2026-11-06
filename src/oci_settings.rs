use serde::Deserialize;
use std::collections::HashMap;

/// Keyed by ociVersion (e.g. "1.3.0").
pub type OciSettings = HashMap<String, OciVersionSettings>;

#[derive(Debug, Deserialize)]
pub struct OciVersionSettings {
    #[serde(default)]
    pub default_env: HashMap<String, String>,
    #[serde(default)]
    pub masked_paths: Vec<String>,
    #[serde(default)]
    pub readonly_paths: Vec<String>,
    #[serde(default)]
    pub namespaces: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
}
