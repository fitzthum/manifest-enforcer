use crate::image::{ImageConfig, ImageConfigProvider};
use k8s_openapi::api::core::v1::{Container, PodSpec};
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

    pub fn validate(&self, container_config: &Spec) -> Vec<Violation> {
        let mut violations = vec![];

        let pod_container = self.expected_pod_container(container_config);
        let verified_image_config = self.verified_image_config(container_config);

        self.check_cwd(
            &mut violations,
            container_config,
            pod_container,
            verified_image_config,
        );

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

    fn verified_image_config(&self, container_config: &Spec) -> Option<&ImageConfig> {
        let reference = container_config
            .annotations()
            .as_ref()?
            .get("io.kubernetes.cri.image-name")?;
        self.image_provider.config_for_reference(reference)
    }

    /// pod_spec -> verified_container_image -> default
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
