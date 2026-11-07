use crate::enforcer::Violation;
use crate::oci_settings::OciSettings;
use k8s_openapi::api::core::v1::{Container, PodSpec};
use oci_spec::runtime::{Mount, Spec};
use std::path::Path;

const SA_MOUNT_PATH: &str = "/var/run/secrets/kubernetes.io/serviceaccount";

/// Mounts can come from a number of different places.
/// There are some default mounts stemming from oci-settings and there
/// are some default k8s mounts.
/// 
/// There are also many different fields in the pod spec that can
/// result in mounts. For now, we only support the most basic cases.
pub fn check_mounts(
    violations: &mut Vec<Violation>,
    container_config: &Spec,
    pod_spec: &PodSpec,
    pod_container: Option<&Container>,
    oci_settings: Option<&OciSettings>,
) {
    let empty = Vec::new();
    let actual_mounts = container_config.mounts().as_ref().unwrap_or(&empty);

    // whether the root filesystem is readonly affects some mount options
    let read_only_root = pod_container
        .and_then(|c| c.security_context.as_ref())
        .and_then(|sc| sc.read_only_root_filesystem)
        .unwrap_or(false);

    check_oci_default_mounts(violations, actual_mounts, oci_settings);
    check_infra_mounts(violations, actual_mounts, read_only_root);
    check_sa_mount(violations, actual_mounts, pod_spec);
}

fn check_oci_default_mounts(
    violations: &mut Vec<Violation>,
    actual_mounts: &[Mount],
    oci_settings: Option<&OciSettings>,
) {
    let Some(settings) = oci_settings else { return };
    for expected in &settings.mounts {
        let opts: Vec<&str> = expected.options.iter().map(|s| s.as_str()).collect();
        require_mount(violations, actual_mounts, &expected.destination, &expected.mount_type, &opts);
    }
}

fn check_infra_mounts(violations: &mut Vec<Violation>, actual_mounts: &[Mount], read_only_root: bool) {
    let rw_or_ro: &[&str] = if read_only_root {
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
        require_mount(violations, actual_mounts, path, expected_type, expected_opts);
    }
}

fn check_sa_mount(violations: &mut Vec<Violation>, actual_mounts: &[Mount], pod_spec: &PodSpec) {
    match pod_spec.automount_service_account_token {
        Some(false) => {
            if actual_mounts.iter().any(|m| m.destination() == Path::new(SA_MOUNT_PATH)) {
                violations.push(Violation {
                    field: format!("mounts[{SA_MOUNT_PATH}]"),
                    expected: "absent".into(),
                    actual: "present".into(),
                });
            }
        }
        _ => {
            require_mount(violations, actual_mounts, SA_MOUNT_PATH, "bind", &["rbind", "rprivate", "ro"]);
        }
    }
}

fn require_mount(
    violations: &mut Vec<Violation>,
    actual_mounts: &[Mount],
    path: &str,
    expected_type: &str,
    expected_opts: &[&str],
) {
    match actual_mounts.iter().find(|m| m.destination() == Path::new(path)) {
        None => {
            violations.push(Violation {
                field: format!("mounts[{path}]"),
                expected: "present".into(),
                actual: "missing".into(),
            });
        }
        Some(actual) => {
            let actual_type = actual.typ().as_ref().map(|t| t.as_str()).unwrap_or("");
            if actual_type != expected_type {
                violations.push(Violation {
                    field: format!("mounts[{path}].type"),
                    expected: expected_type.to_string(),
                    actual: actual_type.to_string(),
                });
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
                violations.push(Violation {
                    field: format!("mounts[{path}].options"),
                    expected: format!("{expected_sorted:?}"),
                    actual: format!("{actual_sorted:?}"),
                });
            }
        }
    }
}
