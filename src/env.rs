use crate::cdi::CdiEdits;
use crate::cluster_settings::ClusterSettings;
use crate::enforcer::Violation;
use crate::image::ImageConfig;
use crate::oci_settings::OciSettings;
use k8s_openapi::api::core::v1::{Container, PodSpec};
use oci_spec::runtime::Spec;
use std::collections::HashMap;

/// Env var keys that are injected by the runtime and not yet validated.
const SKIPPED_ENV_KEYS: &[&str] = &["HOSTNAME"];

/// Env vars are merged from image config, pod spec container env, and
/// cluster service discovery (if enableServiceLinks is true).
///
/// Pod spec env vars override image env vars with the same key.
///
/// valueFrom env vars are not resolved in the pod spec (this happens
/// after webhooks run), so only check that the keys exist.
/// These env vars come directly from the untrusted control plane
/// and should not be blindly trusted by a workload.
/// For a protected interface, use sealed secrets.
pub fn check_env(
    violations: &mut Vec<Violation>,
    container_config: &Spec,
    pod_spec: &PodSpec,
    pod_container: Option<&Container>,
    verified_image_config: Option<&ImageConfig>,
    cluster_settings: &ClusterSettings,
    oci_settings: Option<&OciSettings>,
    cdi_edits: &CdiEdits,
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
    let mut value_from_keys: Vec<String> = Vec::new();
    if let Some(env) = pod_container.and_then(|c| c.env.as_ref()) {
        for var in env {
            if let Some(value) = &var.value {
                expected.insert(var.name.clone(), value.clone());
            // valueFrom keys will be checked separately,
            // since we don't know what values to expect
            } else if var.value_from.is_some() {
                value_from_keys.push(var.name.clone());
            }
        }
    }

    for (key, value) in &cdi_edits.env {
        expected.insert(key.clone(), value.clone());
    }

    // service discovery env vars
    if pod_spec.enable_service_links.unwrap_or(true) {
        for (key, value) in cluster_settings.service_env_vars() {
            expected.insert(key, value);
        }
    }

    for key in SKIPPED_ENV_KEYS {
        expected.remove(*key);
    }

    // now check that the expected keys are actually here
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

    for (key, expected_val) in &expected {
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

    // valueFrom env vars: only check that the key exists
    for key in &value_from_keys {
        if !actual.contains_key(key) {
            violations.push(Violation {
                field: format!("process.env.{key}"),
                expected: "present (valueFrom)".into(),
                actual: "<missing>".into(),
            });
        }
    }

    // finally, make sure that all keys that are present are either skipped keys,
    // valueFrom keys, or expected keys.
    // iow, there should not be any additional env vars besides the ones
    // we have already identified.
    for key in actual.keys() {
        if SKIPPED_ENV_KEYS.contains(&key.as_str()) {
            continue;
        }
        if !expected.contains_key(key) && !value_from_keys.contains(key) {
            violations.push(Violation {
                field: format!("process.env.{key}"),
                expected: "<not set>".into(),
                actual: actual[key].clone(),
            });
        }
    }
}
