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
        self.check_args(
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
