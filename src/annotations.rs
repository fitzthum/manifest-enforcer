use crate::enforcer::Violation;
use k8s_openapi::api::core::v1::Container;
use std::collections::HashMap;

pub fn check_annotations(
    violations: &mut Vec<Violation>,
    annotations: &HashMap<String, String>,
    pod_container: Option<&Container>,
) {
    
    check_image_name(violations, annotations, pod_container);
    check_termination_message(violations, annotations, pod_container);
}

fn check_annotation(
    violations: &mut Vec<Violation>,
    annotations: &HashMap<String, String>,
    key: &str,
    expected: &str,
) {
    match annotations.get(key) {
        None => {
            violations.push(Violation {
                field: format!("annotations[{key}]"),
                expected: expected.to_string(),
                actual: "missing".into(),
            });
        }
        Some(actual) if actual != expected => {
            violations.push(Violation {
                field: format!("annotations[{key}]"),
                expected: expected.to_string(),
                actual: actual.clone(),
            });
        }
        _ => {}
    }
}

/// The container image name is used to access
/// the verified image. This check binds the image verification
/// to the pod spec.
fn check_image_name(
    violations: &mut Vec<Violation>,
    annotations: &HashMap<String, String>,
    pod_container: Option<&Container>,
) {
    if let Some(container) = pod_container {
        if let Some(image) = &container.image {
            check_annotation(
                violations,
                annotations,
                "io.kubernetes.cri.image-name",
                image,
            );
        }
    }
}

/// These annotations are used by the Kata Agent 
/// not by the rustjail or the workload.
/// Since the Kata Agent doesn't check the pod spec,
/// validate here.
fn check_termination_message(
    violations: &mut Vec<Violation>,
    annotations: &HashMap<String, String>,
    pod_container: Option<&Container>,
) {
    let mut path = "/dev/termination-log";
    let mut policy = "File";

    if let Some(container) = pod_container {
        if let Some(p) = container.termination_message_path.as_deref() {
            path = p;
        }
        if let Some(p) = container.termination_message_policy.as_deref() {
            policy = p;
        }
    }

    check_annotation(
        violations,
        annotations,
        "io.kubernetes.container.terminationMessagePath",
        path,
    );
    check_annotation(
        violations,
        annotations,
        "io.kubernetes.container.terminationMessagePolicy",
        policy,
    );
}
