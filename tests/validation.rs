use k8s_openapi::api::core::v1::PodSpec;
use manifest_enforcer::cluster_settings::ClusterSettings;
use manifest_enforcer::enforcer::Enforcer;
use manifest_enforcer::meta_store::MetaStore;
use manifest_enforcer::oci_settings::OciSettingsMap;
use oci_spec::runtime::Spec;
use rstest::rstest;

#[rstest]
#[case::basic_cuda_pod(
    "data/1/pod.json",
    "data/1/meta_store.json",
    "data/1/cluster_settings.json",
    "data/1/oci_settings.json",
    "data/1/c1.json",
)]
#[case::cuda_vectoradd_gpu(
    "data/3/pod.json",
    "data/3/meta_store.json",
    "data/3/cluster_settings.json",
    "data/3/oci_settings.json",
    "data/3/c1.json",
)]
#[case::identity_and_volumes(
    "data/2/pod.json",
    "data/2/meta_store.json",
    "data/2/cluster_settings.json",
    "data/2/oci_settings.json",
    "data/2/c1.json",
)]
fn test_valid_config(
    #[case] pod_path: &str,
    #[case] meta_store_path: &str,
    #[case] cluster_settings_path: &str,
    #[case] oci_settings_path: &str,
    #[case] config_path: &str,
) {
    let pod_spec: PodSpec =
        serde_json::from_str(&std::fs::read_to_string(pod_path).unwrap()).unwrap();
    let cluster_settings: ClusterSettings =
        serde_json::from_str(&std::fs::read_to_string(cluster_settings_path).unwrap()).unwrap();
    let oci_settings: OciSettingsMap =
        serde_json::from_str(&std::fs::read_to_string(oci_settings_path).unwrap()).unwrap();
    let config: Spec =
        serde_json::from_str(&std::fs::read_to_string(config_path).unwrap()).unwrap();

    let cdi_dir = std::path::Path::new(config_path).parent().unwrap();
    let enforcer = Enforcer::new(pod_spec, cluster_settings, oci_settings)
        .with_image_provider(Box::new(MetaStore::with_path(meta_store_path)))
        .with_cdi_dir(cdi_dir);
    let violations = enforcer.validate(&config);

    assert!(
        violations.is_empty(),
        "violations:\n{}",
        violations
            .iter()
            .map(|v| format!("  {v}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
