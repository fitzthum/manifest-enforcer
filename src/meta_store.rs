use std::collections::HashMap;

use log::warn;
use serde::Deserialize;

use crate::image::{ImageConfig, ImageConfigProvider};

const META_STORE_PATH: &str = "/run/kata-containers/image/meta_store.json";

#[derive(Debug, Deserialize)]
struct MetaStoreData {
    image_db: HashMap<String, ImageEntry>,
}

#[derive(Debug, Deserialize)]
struct ImageEntry {
    reference: String,
    image_config: oci_spec::image::ImageConfiguration,
}

pub struct MetaStore {
    path: String,
}

impl MetaStore {
    pub fn new() -> Self {
        Self { path: META_STORE_PATH.into() }
    }

    fn load(&self) -> Option<MetaStoreData> {
        let contents = match std::fs::read_to_string(&self.path) {
            Ok(c) => c,
            Err(e) => {
                warn!("failed to read meta store: {e}");
                return None;
            }
        };
        match serde_json::from_str(&contents) {
            Ok(data) => Some(data),
            Err(e) => {
                warn!("failed to parse meta store: {e}");
                None
            }
        }
    }

    pub fn with_path(path: impl Into<String>) -> Self {
        Self { path: path.into() }
    }
}

impl ImageConfigProvider for MetaStore {
    fn config_for_reference(&self, reference: &str) -> Option<ImageConfig> {
        let data = self.load()?;
        let entry = data.image_db.values().find(|e| e.reference == reference)?;
        let config = entry.image_config.config().as_ref()?.clone();
        Some(config)
    }
}
