use serde::Deserialize;
use std::collections::HashMap;

/// Keyed by ociVersion (e.g. "1.3.0").
pub type OciSettingsMap = HashMap<String, OciSettings>;

#[derive(Debug, Clone, Deserialize)]
pub struct OciSettings {
    #[serde(default)]
    pub default_env: HashMap<String, String>,
    #[serde(default)]
    pub mounts: Vec<OciMount>,
    #[serde(default)]
    pub masked_paths: Vec<String>,
    #[serde(default)]
    pub readonly_paths: Vec<String>,
    #[serde(default)]
    pub namespaces: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OciMount {
    pub destination: String,
    #[serde(rename = "type")]
    pub mount_type: String,
    pub source: String,
    #[serde(default)]
    pub options: Vec<String>,
}
