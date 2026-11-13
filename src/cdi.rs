use log::warn;
use oci_spec::runtime::{Hook, HookBuilder};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const CDI_DIR: &str = "/var/run/cdi";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CdiSpec {
    kind: String,
    #[serde(default)]
    container_edits: ContainerEdits,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContainerEdits {
    #[serde(default)]
    env: Vec<String>,
    #[serde(default)]
    mounts: Vec<CdiMount>,
    #[serde(default)]
    hooks: Vec<CdiHook>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CdiHook {
    hook_name: String,
    path: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CdiMount {
    pub host_path: String,
    pub container_path: String,
    #[serde(default)]
    pub options: Vec<String>,
}

pub struct Cdi {
    dir: PathBuf,
}

impl Cdi {
    pub fn new() -> Self {
        Self { dir: PathBuf::from(CDI_DIR) }
    }

    pub fn with_dir(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn resolve(&self, annotations: &HashMap<String, String>) -> CdiEdits {
        let mut edits = CdiEdits::default();

        let requested_kinds: Vec<&str> = annotations
            .iter()
            .filter(|(k, _)| k.starts_with("cdi.k8s.io/"))
            .filter_map(|(_, v)| v.split_once('=').map(|(kind, _)| kind))
            .collect();

        if requested_kinds.is_empty() {
            return edits;
        }

        let specs = self.load_specs();

        for kind in requested_kinds {
            if let Some(spec) = specs.iter().find(|s| s.kind == kind) {
                for env in &spec.container_edits.env {
                    if let Some((key, value)) = env.split_once('=') {
                        edits.env.insert(key.to_string(), value.to_string());
                    }
                }
                for mount in &spec.container_edits.mounts {
                    edits.mounts.push(CdiMount {
                        host_path: mount.host_path.clone(),
                        container_path: mount.container_path.clone(),
                        options: mount.options.clone(),
                    });
                }
                for hook in &spec.container_edits.hooks {
                    let mut builder = HookBuilder::default().path(&hook.path);
                    if !hook.args.is_empty() {
                        builder = builder.args(hook.args.clone());
                    }
                    if !hook.env.is_empty() {
                        builder = builder.env(hook.env.clone());
                    }
                    if let Ok(oci_hook) = builder.build() {
                        edits.hooks
                            .entry(hook.hook_name.clone())
                            .or_default()
                            .push(oci_hook);
                    }
                }
            }
        }

        edits
    }

    fn load_specs(&self) -> Vec<CdiSpec> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) => {
                warn!("failed to read CDI directory {}: {e}", self.dir.display());
                return vec![];
            }
        };

        let mut specs = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if matches!(path.extension().and_then(|e| e.to_str()), Some("yaml" | "yml" | "json")) {
                if let Some(spec) = Self::load_spec(&path) {
                    specs.push(spec);
                }
            }
        }
        specs
    }

    fn load_spec(path: &Path) -> Option<CdiSpec> {
        let contents = std::fs::read_to_string(path)
            .inspect_err(|e| warn!("failed to read CDI spec {}: {e}", path.display()))
            .ok()?;
        serde_saphyr::from_str(&contents)
            .inspect_err(|e| warn!("failed to parse CDI spec {}: {e}", path.display()))
            .ok()
    }
}

#[derive(Clone, Debug, Default)]
pub struct CdiEdits {
    pub env: HashMap<String, String>,
    pub mounts: Vec<CdiMount>,
    pub hooks: HashMap<String, Vec<Hook>>,
}
