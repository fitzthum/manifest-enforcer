use crate::cluster_settings::ClusterSettings;
use crate::image::{ImageConfig, ImageConfigProvider};
use crate::oci_settings::{OciSettings, OciSettingsMap};
use k8s_openapi::api::core::v1::{Container, PodSpec};
use oci_spec::runtime::Spec;
use std::collections::HashMap;

#[derive(Debug)]
pub struct Violation {
    pub field: String,
    pub expected: String,
    pub actual: String,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "[{}] expected: {}, actual: {}",
            self.field, self.expected, self.actual
        )
    }
}

/// Env var keys that are injected by the runtime and not yet validated.
const SKIPPED_ENV_KEYS: &[&str] = &["HOSTNAME"];

pub struct Enforcer {
    pod_spec: PodSpec,
    image_provider: Box<dyn ImageConfigProvider>,
    cluster_settings: ClusterSettings,
    oci_settings: OciSettingsMap,
}

impl Enforcer {
    pub fn new(
        pod_spec: PodSpec,
        image_provider: Box<dyn ImageConfigProvider>,
        cluster_settings: ClusterSettings,
        oci_settings: OciSettingsMap,
    ) -> Self {
        Self {
            pod_spec,
            image_provider,
            cluster_settings,
            oci_settings,
        }
    }

    pub fn validate(&self, container_config: &Spec) -> Vec<Violation> {
        let mut violations = vec![];

        let pod_container = self.expected_pod_container(container_config);
        let verified_image_config = self.verified_image_config(container_config);
        let oci_settings = self.oci_settings_for_version(container_config);

        self.check_cwd(
            &mut violations,
            container_config,
            pod_container,
            verified_image_config,
        );
        self.check_args(
            &mut violations,
            container_config,
            pod_container,
            verified_image_config,
        );
        self.check_user(
            &mut violations,
            container_config,
            pod_container,
            verified_image_config,
        );
        self.check_terminal(&mut violations, container_config);
        self.check_no_new_privileges(&mut violations, container_config, pod_container);
        self.check_env(
            &mut violations,
            container_config,
            pod_container,
            verified_image_config,
            oci_settings,
        );
        self.check_capabilities(
            &mut violations,
            container_config,
            pod_container,
            oci_settings,
        );
        crate::mounts::check_mounts(
            &mut violations,
            container_config,
            &self.pod_spec,
            pod_container,
            oci_settings,
        );
        if let Some(annotations) = container_config.annotations() {
            crate::annotations::check_annotations(&mut violations, annotations, pod_container);
        }
        self.check_masked_paths(&mut violations, container_config, oci_settings);
        self.check_readonly_paths(&mut violations, container_config, oci_settings);
        self.check_namespaces(&mut violations, container_config, oci_settings);

        violations
    }

    fn expected_pod_container(&self, container_config: &Spec) -> Option<&Container> {
        let name = container_config
            .annotations()
            .as_ref()?
            .get("io.kubernetes.cri.container-name")?;
        self.pod_spec
            .containers
            .iter()
            .chain(self.pod_spec.init_containers.iter().flatten())
            .find(|c| c.name == *name)
    }

    fn oci_settings_for_version(&self, container_config: &Spec) -> Option<&OciSettings> {
        self.oci_settings.get(container_config.version())
    }

    fn verified_image_config(&self, container_config: &Spec) -> Option<&ImageConfig> {
        let reference = container_config
            .annotations()
            .as_ref()?
            .get("io.kubernetes.cri.image-name")?;
        self.image_provider.config_for_reference(reference)
    }

    /// pod_spec -> verified_image
    ///
    /// There is a difference in terminology between the pod spec and the
    /// container image.
    ///
    /// More specifically, the cmd of the pod spec overrides
    /// the entrypoint of the container image and the
    /// args of the pod spec override the command of the entrypoint.
    ///
    /// The final args can be composed of information from both sources,
    /// e.g. if the pod sets args but not an entrypoint.
    fn check_args(
        &self,
        violations: &mut Vec<Violation>,
        container_config: &Spec,
        pod_container: Option<&Container>,
        verified_image_config: Option<&ImageConfig>,
    ) {
        let pod_command = pod_container.and_then(|c| c.command.as_deref());
        let pod_args = pod_container.and_then(|c| c.args.as_deref());
        let image_entrypoint = verified_image_config.and_then(|ic| ic.entrypoint().as_deref());
        let image_cmd = verified_image_config.and_then(|ic| ic.cmd().as_deref());

        // Note that we do not check for invalid combinations in the pod_spec plus image
        // (e.g. neither one setting any entrypoint) since these configs are trusted.
        let expected: Vec<&str> = match (pod_command, pod_args) {
            (Some(cmd), Some(args)) => cmd.iter().chain(args).map(|s| s.as_str()).collect(),
            (Some(cmd), None) => cmd.iter().map(|s| s.as_str()).collect(),
            (None, Some(args)) => image_entrypoint
                .unwrap_or_default()
                .iter()
                .map(|s| s.as_str())
                .chain(args.iter().map(|s| s.as_str()))
                .collect(),
            (None, None) => image_entrypoint
                .unwrap_or_default()
                .iter()
                .chain(image_cmd.unwrap_or_default().iter())
                .map(|s| s.as_str())
                .collect(),
        };

        let actual: Vec<&str> = container_config
            .process()
            .as_ref()
            .and_then(|p| p.args().as_deref())
            .unwrap_or_default()
            .iter()
            .map(|s| s.as_str())
            .collect();

        if actual != expected {
            violations.push(Violation {
                field: "process.args".into(),
                expected: format!("{expected:?}"),
                actual: format!("{actual:?}"),
            });
        }
    }

    /// Checks uid, gid, and additionalGids.
    ///
    /// uid/gid: container securityContext -> pod securityContext -> image User -> default 0:0
    /// additionalGids: primary gid + pod supplementalGroups + pod fsGroup
    ///
    /// Image User is only parsed as numeric for now (e.g. "1000" or "1000:2000").
    /// Username resolution from /etc/passwd and /etc/group is not yet implemented.
    fn check_user(
        &self,
        violations: &mut Vec<Violation>,
        container_config: &Spec,
        pod_container: Option<&Container>,
        verified_image_config: Option<&ImageConfig>,
    ) {
        let container_sc = pod_container.and_then(|c| c.security_context.as_ref());
        let pod_sc = self.pod_spec.security_context.as_ref();

        let (image_uid, image_gid) =
            parse_image_user(verified_image_config.and_then(|ic| ic.user().as_deref()));

        let expected_uid = container_sc
            .and_then(|sc| sc.run_as_user)
            .or_else(|| pod_sc.and_then(|sc| sc.run_as_user))
            .map(|u| u as u32)
            .or(image_uid)
            .unwrap_or(0);

        let expected_gid = container_sc
            .and_then(|sc| sc.run_as_group)
            .or_else(|| pod_sc.and_then(|sc| sc.run_as_group))
            .map(|g| g as u32)
            .or(image_gid)
            .unwrap_or(0);

        // containerd always includes the primary GID
        let mut expected_additional_gids: Vec<u32> = vec![expected_gid];

        if let Some(supplemental) = pod_sc.and_then(|sc| sc.supplemental_groups.as_ref()) {
            for gid in supplemental {
                let gid = *gid as u32;
                if !expected_additional_gids.contains(&gid) {
                    expected_additional_gids.push(gid);
                }
            }
        }

        if let Some(fs_group) = pod_sc.and_then(|sc| sc.fs_group) {
            let gid = fs_group as u32;
            if !expected_additional_gids.contains(&gid) {
                expected_additional_gids.push(gid);
            }
        }

        let process = container_config.process().as_ref();
        let (actual_uid, actual_gid) = process
            .map(|p| (p.user().uid(), p.user().gid()))
            .unwrap_or((0, 0));
        let actual_additional_gids: Vec<u32> = process
            .and_then(|p| p.user().additional_gids().as_ref())
            .cloned()
            .unwrap_or_default();

        if actual_uid != expected_uid {
            violations.push(Violation {
                field: "process.user.uid".into(),
                expected: expected_uid.to_string(),
                actual: actual_uid.to_string(),
            });
        }

        if actual_gid != expected_gid {
            violations.push(Violation {
                field: "process.user.gid".into(),
                expected: expected_gid.to_string(),
                actual: actual_gid.to_string(),
            });
        }

        if actual_additional_gids != expected_additional_gids {
            violations.push(Violation {
                field: "process.user.additionalGids".into(),
                expected: format!("{expected_additional_gids:?}"),
                actual: format!("{actual_additional_gids:?}"),
            });
        }
    }

    /// We do not allow adding a terminal to a container.
    fn check_terminal(
        &self,
        violations: &mut Vec<Violation>,
        container_config: &Spec,
    ) {
        let actual = container_config
            .process()
            .as_ref()
            .and_then(|p| p.terminal())
            .unwrap_or(false);

        if actual {
            violations.push(Violation {
                field: "process.terminal".into(),
                expected: "false".into(),
                actual: "true".into(),
            });
        }
    }

    /// Derived from securityContext.allowPrivilegeEscalation (container -> pod).
    /// allowPrivilegeEscalation=false means noNewPrivileges=true.
    /// Default is allowPrivilegeEscalation=true (noNewPrivileges=false).
    fn check_no_new_privileges(
        &self,
        violations: &mut Vec<Violation>,
        container_config: &Spec,
        pod_container: Option<&Container>,
    ) {
        let container_sc = pod_container.and_then(|c| c.security_context.as_ref());

        let allow_escalation = container_sc
            .and_then(|sc| sc.allow_privilege_escalation)
            .unwrap_or(true);

        let expected = !allow_escalation;

        let actual = container_config
            .process()
            .as_ref()
            .and_then(|p| p.no_new_privileges())
            .unwrap_or(false);

        if actual != expected {
            violations.push(Violation {
                field: "process.noNewPrivileges".into(),
                expected: expected.to_string(),
                actual: actual.to_string(),
            });
        }
    }

    /// Env vars are merged from image config, pod spec container env, and
    /// cluster service discovery (if enableServiceLinks is true).
    ///
    /// Pod spec env vars override image env vars with the same key.
    /// valueFrom (configMap, secret, fieldRef) is not yet handled.
    fn check_env(
        &self,
        violations: &mut Vec<Violation>,
        container_config: &Spec,
        pod_container: Option<&Container>,
        verified_image_config: Option<&ImageConfig>,
        oci_settings: Option<&OciSettings>,
    ) {
        let mut expected: HashMap<String, String> = oci_settings
            .map(|s| s.default_env.clone())
            .unwrap_or_default();

        // image env vars (override defaults)
        if let Some(env) = verified_image_config.and_then(|ic| ic.env().as_ref()) {
            for var in env {
                if let Some((key, value)) = var.split_once('=') {
                    expected.insert(key.to_string(), value.to_string());
                }
            }
        }

        // pod spec container env
        if let Some(env) = pod_container.and_then(|c| c.env.as_ref()) {
            for var in env {
                if let Some(value) = &var.value {
                    expected.insert(var.name.clone(), value.clone());
                }
            }
        } 

        // service discovery env vars
        if self.pod_spec.enable_service_links.unwrap_or(true) {
            for (key, value) in self.cluster_settings.service_env_vars() {
                expected.insert(key, value);
            }
        }

        let actual: HashMap<String, String> = container_config
            .process()
            .as_ref()
            .and_then(|p| p.env().as_ref())
            .map(|env| {
                env.iter()
                    .filter_map(|var| var.split_once('='))
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        for key in SKIPPED_ENV_KEYS {
            expected.remove(*key);
        }

        for (key, expected_val) in &expected {
            if SKIPPED_ENV_KEYS.contains(&key.as_str()) {
                continue;
            }
            match actual.get(key) {
                None => violations.push(Violation {
                    field: format!("process.env.{key}"),
                    expected: expected_val.clone(),
                    actual: "<missing>".into(),
                }),
                Some(actual_val) if actual_val != expected_val => {
                    violations.push(Violation {
                        field: format!("process.env.{key}"),
                        expected: expected_val.clone(),
                        actual: actual_val.clone(),
                    });
                }
                _ => {}
            }
        }

        for key in actual.keys() {
            if SKIPPED_ENV_KEYS.contains(&key.as_str()) {
                continue;
            }
            if !expected.contains_key(key) {
                violations.push(Violation {
                    field: format!("process.env.{key}"),
                    expected: "<not set>".into(),
                    actual: actual[key].clone(),
                });
            }
        }
    }

    /// Mounts are created from a number of sources.
    /// Some mounts are part of the oci-settings.
    /// There are also a number entries in the pod-spec
    /// that can result in a mount.
    ///
    /// For now, we only handle a few cases.
    /// oci_settings defines required masked paths. Additional paths from the
    /// host containerd are allowed (masking is additive/restrictive).
    fn check_masked_paths(
        &self,
        violations: &mut Vec<Violation>,
        container_config: &Spec,
        oci_settings: Option<&OciSettings>,
    ) {
        let required: Vec<&str> = oci_settings
            .map(|s| s.masked_paths.iter().map(|s| s.as_str()).collect())
            .unwrap_or_default();

        let actual: Vec<&str> = container_config
            .linux()
            .as_ref()
            .and_then(|l| l.masked_paths().as_deref())
            .unwrap_or_default()
            .iter()
            .map(|s| s.as_str())
            .collect();

        let missing: Vec<&str> = required
            .iter()
            .filter(|p| !actual.contains(p))
            .copied()
            .collect();

        if !missing.is_empty() {
            violations.push(Violation {
                field: "linux.maskedPaths".into(),
                expected: format!("at least {required:?}"),
                actual: format!("missing {missing:?}"),
            });
        }
    }

    /// OCI defaults from oci_settings, modified by pod spec add/drop.
    /// add/drop apply to bounding, effective, and permitted.
    /// Inheritable and ambient are expected to be empty.
    fn check_capabilities(
        &self,
        violations: &mut Vec<Violation>,
        container_config: &Spec,
        pod_container: Option<&Container>,
        oci_settings: Option<&OciSettings>,
    ) {
        // Start with default caps from OCI settings
        let mut expected: Vec<String> = oci_settings
            .map(|s| {
                s.capabilities
                    .iter()
                    .map(|c| c.strip_prefix("CAP_").unwrap_or(c).to_string())
                    .collect()
            })
            .unwrap_or_default();

        // The pod spec can add and remove caps
        let k8s_caps = pod_container
            .and_then(|c| c.security_context.as_ref())
            .and_then(|sc| sc.capabilities.as_ref());

        if let Some(caps) = k8s_caps {
            if let Some(drop) = &caps.drop {
                if drop.iter().any(|c| c == "ALL") {
                    expected.clear();
                } else {
                    let drop_normalized: Vec<String> = drop
                        .iter()
                        .map(|c| c.strip_prefix("CAP_").unwrap_or(c).to_string())
                        .collect();
                    expected.retain(|c| !drop_normalized.contains(c));
                }
            }
            if let Some(add) = &caps.add {
                for cap in add {
                    let normalized = cap.strip_prefix("CAP_").unwrap_or(cap).to_string();
                    if !expected.contains(&normalized) {
                        expected.push(normalized);
                    }
                }
            }
        }

        expected.sort();

        let actual_caps = container_config
            .process()
            .as_ref()
            .and_then(|p| p.capabilities().as_ref());

        // With containerd, these should be equal
        let cap_sets = [
            ("bounding", actual_caps.and_then(|c| c.bounding().as_ref())),
            ("effective", actual_caps.and_then(|c| c.effective().as_ref())),
            ("permitted", actual_caps.and_then(|c| c.permitted().as_ref())),
        ];

        for (name, actual) in cap_sets {
            let mut actual_sorted: Vec<String> = actual
                .map(|caps| caps.iter().map(|c| c.to_string()).collect())
                .unwrap_or_default();
            actual_sorted.sort();

            if actual_sorted != expected {
                violations.push(Violation {
                    field: format!("process.capabilities.{name}"),
                    expected: format!("{expected:?}"),
                    actual: format!("{actual_sorted:?}"),
                });
            }
        }

        // With containerd these are expected to be empty.
        let empty_sets = [
            ("inheritable", actual_caps.and_then(|c| c.inheritable().as_ref())),
            ("ambient", actual_caps.and_then(|c| c.ambient().as_ref())),
        ];

        for (name, actual) in empty_sets {
            let actual_list: Vec<String> = actual
                .map(|caps| caps.iter().map(|c| c.to_string()).collect())
                .unwrap_or_default();

            if !actual_list.is_empty() {
                violations.push(Violation {
                    field: format!("process.capabilities.{name}"),
                    expected: "[]".into(),
                    actual: format!("{actual_list:?}"),
                });
            }
        }
    }

    /// Namespaces must match oci settings exactly.
    /// Namespace paths are not checked.
    /// The Kata Agent is assumed to generate the paths correctly.
    fn check_namespaces(
        &self,
        violations: &mut Vec<Violation>,
        container_config: &Spec,
        oci_settings: Option<&OciSettings>,
    ) {
        let mut expected: Vec<&str> = oci_settings
            .map(|s| s.namespaces.iter().map(|s| s.as_str()).collect())
            .unwrap_or_default();
        expected.sort();

        let mut actual: Vec<String> = container_config
            .linux()
            .as_ref()
            .and_then(|l| l.namespaces().as_deref())
            .unwrap_or_default()
            .iter()
            .map(|ns| serde_json::to_value(ns.typ()).unwrap().as_str().unwrap().to_string())
            .collect();
        actual.sort();

        if actual.iter().map(|s| s.as_str()).collect::<Vec<_>>() != expected {
            violations.push(Violation {
                field: "linux.namespaces".into(),
                expected: format!("{expected:?}"),
                actual: format!("{actual:?}"),
            });
        }
    }

    /// oci_settings defines required readonly paths. Additional paths from the
    /// host containerd are allowed (readonly is additive/restrictive).
    fn check_readonly_paths(
        &self,
        violations: &mut Vec<Violation>,
        container_config: &Spec,
        oci_settings: Option<&OciSettings>,
    ) {
        let required: Vec<&str> = oci_settings
            .map(|s| s.readonly_paths.iter().map(|s| s.as_str()).collect())
            .unwrap_or_default();

        let actual: Vec<&str> = container_config
            .linux()
            .as_ref()
            .and_then(|l| l.readonly_paths().as_deref())
            .unwrap_or_default()
            .iter()
            .map(|s| s.as_str())
            .collect();

        let missing: Vec<&str> = required
            .iter()
            .filter(|p| !actual.contains(p))
            .copied()
            .collect();

        if !missing.is_empty() {
            violations.push(Violation {
                field: "linux.readonlyPaths".into(),
                expected: format!("at least {required:?}"),
                actual: format!("missing {missing:?}"),
            });
        }
    }

    /// pod_spec -> verified_image -> default
    fn check_cwd(
        &self,
        violations: &mut Vec<Violation>,
        container_config: &Spec,
        pod_container: Option<&Container>,
        verified_image_config: Option<&ImageConfig>,
    ) {
        let expected = pod_container
            .and_then(|c| c.working_dir.as_deref())
            .or_else(|| {
                verified_image_config
                    .and_then(|ic| ic.working_dir().as_deref())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("/");

        let actual = container_config
            .process()
            .as_ref()
            .map(|p| p.cwd().to_string_lossy())
            .unwrap_or_default();

        if actual != expected {
            violations.push(Violation {
                field: "process.cwd".into(),
                expected: expected.into(),
                actual: actual.into_owned(),
            });
        }
    }
}

fn parse_image_user(user: Option<&str>) -> (Option<u32>, Option<u32>) {
    let Some(user) = user.filter(|s| !s.is_empty()) else {
        return (None, None);
    };

    if let Some((uid_str, gid_str)) = user.split_once(':') {
        (uid_str.parse().ok(), gid_str.parse().ok())
    } else {
        (user.parse().ok(), None)
    }
}
