use std::collections::HashMap;
use std::path::Path;

use k8s_openapi::api::core::v1::PodSpec;
use log::info;
use serde::Deserialize;

use crate::cluster_settings::ClusterSettings;
use crate::oci_settings::OciSettingsMap;

const DEFAULT_OCI_SETTINGS: &str = include_str!("default_oci_settings.json");

#[derive(Debug, Deserialize)]
struct InitData {
    data: HashMap<String, String>,
}

pub struct ParsedInitData {
    pub pod_spec: PodSpec,
    pub cluster_settings: ClusterSettings,
    pub oci_settings: OciSettingsMap,
}

impl ParsedInitData {
    pub fn from_file(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let contents = std::fs::read_to_string(path)?;
        let initdata: InitData = toml::from_str(&contents)?;

        let pod_spec: PodSpec = serde_json::from_str(
            initdata.data.get("pod-spec.json")
                .ok_or("missing pod-spec.json in init-data")?,
        )?;

        let cluster_settings: ClusterSettings = match initdata.data.get("cluster-settings.json") {
            Some(json) => serde_json::from_str(json)?,
            None => {
                info!("no cluster-settings.json in init-data, using empty defaults");
                ClusterSettings { services: vec![] }
            }
        };

        let oci_settings: OciSettingsMap = match initdata.data.get("oci-settings.json") {
            Some(json) => serde_json::from_str(json)?,
            None => {
                info!("no oci-settings.json in init-data, using built-in defaults");
                serde_json::from_str(DEFAULT_OCI_SETTINGS)?
            }
        };

        Ok(Self {
            pod_spec,
            cluster_settings,
            oci_settings,
        })
    }
}
