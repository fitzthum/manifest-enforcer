use k8s_openapi::api::core::v1::PodSpec;
use manifest_enforcer::enforcer::{container_name, Enforcer};
use manifest_enforcer::meta_store::MetaStore;
use oci_spec::runtime::Spec;
use rstest::rstest;

#[rstest]
#[case::basic_cuda_pod("data/1/pod.json", "data/1/meta_store.json", "data/1/c1.json")]
fn test_valid_config(
    #[case] pod_path: &str,
    #[case] meta_store_path: &str,
    #[case] config_path: &str,
) {
    let pod_spec: PodSpec =
        serde_json::from_str(&std::fs::read_to_string(pod_path).unwrap()).unwrap();
    let image_store: MetaStore =
        serde_json::from_str(&std::fs::read_to_string(meta_store_path).unwrap()).unwrap();
    let config: Spec =
        serde_json::from_str(&std::fs::read_to_string(config_path).unwrap()).unwrap();

    let enforcer = Enforcer::new(pod_spec, Box::new(image_store));
    let violations = enforcer.validate(&config);
    let name = container_name(&config).unwrap_or("<unknown>");

    assert!(
        violations.is_empty(),
        "container '{name}' had violations:\n{}",
        violations
            .iter()
            .map(|v| format!("  {v}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
