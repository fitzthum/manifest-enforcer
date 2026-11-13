use log::warn;
use oci_spec::runtime::{Hook, HookBuilder, LinuxDevice, LinuxDeviceBuilder, LinuxDeviceType};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const CDI_DIR: &str = "/var/run/cdi";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CdiSpec {
    kind: String,
    #[serde(default)]
    devices: Vec<CdiDevice>,
    #[serde(default)]
    container_edits: ContainerEdits,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CdiDevice {
    name: String,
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
    #[serde(default)]
    device_nodes: Vec<CdiDeviceNode>,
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CdiDeviceNode {
    path: String,
    #[serde(default, rename = "type")]
    typ: Option<String>,
    #[serde(default)]
    major: i64,
    #[serde(default)]
    minor: i64,
    #[serde(default)]
    file_mode: Option<u32>,
    #[serde(default)]
    uid: Option<u32>,
    #[serde(default)]
    gid: Option<u32>,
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

        let requested: Vec<(&str, &str)> = annotations
            .iter()
            .filter(|(k, _)| k.starts_with("cdi.k8s.io/"))
            .filter_map(|(_, v)| v.split_once('='))
            .collect();

        if requested.is_empty() {
            return edits;
        }

        let specs = self.load_cdi_specs();

        for (kind, device_name) in requested {
            if let Some(spec) = specs.iter().find(|s| s.kind == kind) {
                Self::collect_edits(&mut edits, &spec.container_edits);
                if let Some(device) = spec.devices.iter().find(|d| d.name == device_name) {
                    Self::collect_edits(&mut edits, &device.container_edits);
                }
            }
        }

        edits
    }

    /// The CDI YAML can specify edits associated with different objects.
    /// This is the common code for parsing those edits.
    fn collect_edits(edits: &mut CdiEdits, container_edits: &ContainerEdits) {
        Self::collect_env(edits, &container_edits.env);
        Self::collect_mounts(edits, &container_edits.mounts);
        Self::collect_hooks(edits, &container_edits.hooks);
        Self::collect_devices(edits, &container_edits.device_nodes);
    }

    fn collect_env(edits: &mut CdiEdits, env: &[String]) {
        for entry in env {
            if let Some((key, value)) = entry.split_once('=') {
                edits.env.insert(key.to_string(), value.to_string());
            }
        }
    }

    fn collect_mounts(edits: &mut CdiEdits, mounts: &[CdiMount]) {
        for mount in mounts {
            edits.mounts.push(CdiMount {
                host_path: mount.host_path.clone(),
                container_path: mount.container_path.clone(),
                options: mount.options.clone(),
            });
        }
    }

    fn collect_hooks(edits: &mut CdiEdits, hooks: &[CdiHook]) {
        for hook in hooks {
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

    fn collect_devices(edits: &mut CdiEdits, device_nodes: &[CdiDeviceNode]) {
        for node in device_nodes {
            let typ = match node.typ.as_deref() {
                Some("b") => LinuxDeviceType::B,
                Some("u") => LinuxDeviceType::U,
                Some("p") => LinuxDeviceType::P,
                _ => LinuxDeviceType::C,
            };
            let mut builder = LinuxDeviceBuilder::default()
                .typ(typ)
                .path(&node.path)
                .major(node.major)
                .minor(node.minor);
            if let Some(mode) = node.file_mode {
                builder = builder.file_mode(mode);
            }
            if let Some(uid) = node.uid {
                builder = builder.uid(uid);
            }
            if let Some(gid) = node.gid {
                builder = builder.gid(gid);
            }
            if let Ok(device) = builder.build() {
                edits.devices.push(device);
            }
        }
    }

    /// Find all CDI files and load them.
    /// For now, we only have nvidia.yaml, but there may be
    /// more supported devices in the future.
    fn load_cdi_specs(&self) -> Vec<CdiSpec> {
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
                if let Some(spec) = Self::load_cdi_spec(&path) {
                    specs.push(spec);
                }
            }
        }
        specs
    }

    fn load_cdi_spec(path: &Path) -> Option<CdiSpec> {
        let contents = std::fs::read_to_string(path)
            .inspect_err(|e| warn!("failed to read CDI spec {}: {e}", path.display()))
            .ok()?;
        serde_saphyr::from_str(&contents)
            .inspect_err(|e| warn!("failed to parse CDI spec {}: {e}", path.display()))
            .ok()
    }
}

/// Fields that will be added to the container.
#[derive(Clone, Debug, Default)]
pub struct CdiEdits {
    pub env: HashMap<String, String>,
    pub mounts: Vec<CdiMount>,
    pub hooks: HashMap<String, Vec<Hook>>,
    pub devices: Vec<LinuxDevice>,
}
