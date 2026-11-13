use crate::cdi::CdiEdits;
use crate::enforcer::Violation;
use crate::oci_settings::OciSettings;
use k8s_openapi::api::core::v1::{Container, PodSpec};
use oci_spec::runtime::{Mount, Spec};
use std::collections::HashSet;
use std::path::Path;

const SA_MOUNT_PATH: &str = "/var/run/secrets/kubernetes.io/serviceaccount";

/// Mounts can come from a number of different places.
/// There are some default mounts stemming from oci-settings and there
/// are some default k8s mounts.
/// 
/// There are also many different fields in the pod spec that can
/// result in mounts. For now, we only support the most basic cases.
pub struct MountChecker {
    actual_mounts: Vec<Mount>,
    read_only_root: bool,
    pod_spec: PodSpec,
    pod_container: Option<Container>,
    oci_settings: Option<OciSettings>,
    cdi_edits: CdiEdits,
    known: HashSet<String>,
    violations: Vec<Violation>,
}

impl MountChecker {
    pub fn new(
        container_config: &Spec,
        pod_spec: &PodSpec,
        pod_container: Option<&Container>,
        oci_settings: Option<&OciSettings>,
        cdi_edits: &CdiEdits,
    ) -> Self {
        let read_only_root = pod_container
            .and_then(|c| c.security_context.as_ref())
            .and_then(|sc| sc.read_only_root_filesystem)
            .unwrap_or(false);

        Self {
            actual_mounts: container_config.mounts().clone().unwrap_or_default(),
            read_only_root,
            pod_spec: pod_spec.clone(),
            pod_container: pod_container.cloned(),
            oci_settings: oci_settings.cloned(),
            cdi_edits: cdi_edits.clone(),
            known: HashSet::new(),
            violations: Vec::new(),
        }
    }

    pub fn check(mut self) -> Vec<Violation> {
        self.check_oci_defaults();
        self.check_infra();
        self.check_sa();
        self.check_volumes();
        self.check_cdi();
        self.check_unexpected();
        self.violations
    }

    fn require_mount(&mut self, path: &str, expected_type: Option<&str>, expected_opts: &[&str]) {
        self.known.insert(path.to_string());

        match self.actual_mounts.iter().find(|m| m.destination() == Path::new(path)) {
            None => {
                self.violations.push(Violation {
                    field: format!("mounts[{path}]"),
                    expected: "present".into(),
                    actual: "missing".into(),
                });
            }
            Some(actual) => {
                if let Some(expected_type) = expected_type {
                    let actual_type = actual.typ().as_ref().map(|t| t.as_str()).unwrap_or("");
                    if actual_type != expected_type {
                        self.violations.push(Violation {
                            field: format!("mounts[{path}].type"),
                            expected: expected_type.to_string(),
                            actual: actual_type.to_string(),
                        });
                    }
                }

                let mut expected_sorted = expected_opts.to_vec();
                expected_sorted.sort();
                let mut actual_sorted: Vec<&str> = actual
                    .options()
                    .as_ref()
                    .map(|o| o.iter().map(|s| s.as_str()).collect())
                    .unwrap_or_default();
                actual_sorted.sort();

                if actual_sorted != expected_sorted {
                    self.violations.push(Violation {
                        field: format!("mounts[{path}].options"),
                        expected: format!("{expected_sorted:?}"),
                        actual: format!("{actual_sorted:?}"),
                    });
                }
            }
        }
    }

    fn check_oci_defaults(&mut self) {
        let Some(settings) = &self.oci_settings else { return };
        let mounts: Vec<_> = settings.mounts.iter().map(|m| {
            (m.destination.clone(), m.mount_type.clone(), m.options.clone())
        }).collect();
        for (dest, mount_type, opts) in &mounts {
            let opts: Vec<&str> = opts.iter().map(|s| s.as_str()).collect();
            self.require_mount(dest, Some(mount_type), &opts);
        }
    }

    fn check_infra(&mut self) {
        let rw_or_ro: &[&str] = if self.read_only_root {
            &["rbind", "rprivate", "ro"]
        } else {
            &["rbind", "rprivate", "rw"]
        };

        let infra_mounts: &[(&str, &str, &[&str])] = &[
            ("/etc/hosts", "bind", &["rbind", "rprivate", "rw"]),
            ("/etc/hostname", "bind", rw_or_ro),
            ("/etc/resolv.conf", "bind", rw_or_ro),
            ("/dev/termination-log", "bind", &["rbind", "rprivate", "rw"]),
            ("/dev/shm", "bind", &["rbind"]),
        ];

        for (path, expected_type, expected_opts) in infra_mounts {
            self.require_mount(path, Some(expected_type), expected_opts);
        }
    }

    fn check_sa(&mut self) {
        // Only handle the case where the service account is automounted.
        // Otherwise, the SA will show up in check_volumes below if it is specified.
        if let Some(false) = self.pod_spec.automount_service_account_token {
            self.known.insert(SA_MOUNT_PATH.to_string());
            if self.actual_mounts.iter().any(|m| m.destination() == Path::new(SA_MOUNT_PATH)) {
                self.violations.push(Violation {
                    field: format!("mounts[{SA_MOUNT_PATH}]"),
                    expected: "absent".into(),
                    actual: "present".into(),
                });
            }
        }
    }

    fn check_volumes(&mut self) {
        let volume_mounts = match self.pod_container.as_ref().and_then(|c| c.volume_mounts.as_ref()) {
            Some(vms) => vms.clone(),
            None => return,
        };

        for vm in &volume_mounts {
            let opts: &[&str] = if vm.read_only.unwrap_or(false) {
                &["rbind", "rprivate", "ro"]
            } else {
                &["rbind", "rprivate", "rw"]
            };

            self.require_mount(&vm.mount_path, Some("bind"), opts);
        }
    }

    fn check_cdi(&mut self) {
        let cdi_mounts = self.cdi_edits.mounts.clone();
        for m in &cdi_mounts {
            let opts: Vec<&str> = m.options.iter().map(|s| s.as_str()).collect();
            self.require_mount(&m.container_path, None, &opts);
        }
    }

    fn check_unexpected(&mut self) {
        for mount in &self.actual_mounts {
            let dest = mount.destination().to_string_lossy().to_string();
            if !self.known.contains(&dest) {
                self.violations.push(Violation {
                    field: format!("mounts[{dest}]"),
                    expected: "not present".into(),
                    actual: "unexpected mount".into(),
                });
            }
        }
    }
}
