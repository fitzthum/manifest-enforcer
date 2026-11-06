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
        self.check_user(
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

/// Parse the image config User string into (uid, gid).
/// Handles "uid", "uid:gid", and returns None for non-numeric values.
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
