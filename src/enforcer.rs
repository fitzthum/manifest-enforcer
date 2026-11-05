use crate::image::ImageConfigProvider;
use k8s_openapi::api::core::v1::PodSpec;
use oci_spec::runtime::Spec;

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

pub struct Enforcer {
    pod_spec: PodSpec,
    image_provider: Box<dyn ImageConfigProvider>,
}

impl Enforcer {
    pub fn new(pod_spec: PodSpec, image_provider: Box<dyn ImageConfigProvider>) -> Self {
        Self {
            pod_spec,
            image_provider,
        }
    }

    pub fn validate(&self, spec: &Spec) -> Vec<Violation> {
        let violations = vec![];

        violations
    }
}

pub fn container_name(spec: &Spec) -> Option<&str> {
    spec.annotations()
        .as_ref()?
        .get("io.kubernetes.cri.container-name")
        .map(|s| s.as_str())
}

pub fn image_name(spec: &Spec) -> Option<&str> {
    spec.annotations()
        .as_ref()?
        .get("io.kubernetes.cri.image-name")
        .map(|s| s.as_str())
}
