use serde::Deserialize;
use std::collections::HashMap;

use crate::image::{ImageConfig, ImageConfigProvider};

#[derive(Debug, Deserialize)]
pub struct MetaStore {
    image_db: HashMap<String, ImageEntry>,
}

#[derive(Debug, Deserialize)]
struct ImageEntry {
    reference: String,
    image_config: oci_spec::image::ImageConfiguration,
}

impl ImageConfigProvider for MetaStore {
    fn config_for_reference(&self, reference: &str) -> Option<&ImageConfig> {
        self.image_db
            .values()
            .find(|e| e.reference == reference)
            .and_then(|e| e.image_config.config().as_ref())
    }
}
