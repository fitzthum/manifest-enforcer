use crate::cdi::CdiEdits;
use crate::enforcer::Violation;
use oci_spec::runtime::{Hook, Spec};
use std::collections::HashMap;

pub fn check_hooks(violations: &mut Vec<Violation>, container_config: &Spec, cdi_edits: &CdiEdits) {
    let Some(hooks) = container_config.hooks() else {
        return;
    };

    let mut expected: HashMap<&str, Vec<Hook>> = HashMap::new();

    for (name, cdi_hooks) in &cdi_edits.hooks {
        expected.entry(name.as_str()).or_default().extend(cdi_hooks.clone());
    }

    check_hook_set(violations, "prestart", hooks.prestart().as_ref(), &expected);
    check_hook_set(violations, "poststart", hooks.poststart().as_ref(), &expected);
    check_hook_set(violations, "poststop", hooks.poststop().as_ref(), &expected);
    check_hook_set(violations, "createRuntime", hooks.create_runtime().as_ref(), &expected);
    check_hook_set(violations, "createContainer", hooks.create_container().as_ref(), &expected);
    check_hook_set(violations, "startContainer", hooks.start_container().as_ref(), &expected);
}

fn sorted_hooks(hooks: &[Hook]) -> Vec<&Hook> {
    let mut sorted: Vec<&Hook> = hooks.iter().collect();
    sorted.sort_by_key(|h| (h.path(), h.args().as_ref()));
    sorted
}

fn check_hook_set(
    violations: &mut Vec<Violation>,
    name: &str,
    actual: Option<&Vec<Hook>>,
    expected: &HashMap<&str, Vec<Hook>>,
) {
    let actual_hooks = sorted_hooks(actual.map(|v| v.as_slice()).unwrap_or_default());
    let expected_hooks = expected.get(name).cloned().unwrap_or_default();
    let expected_hooks = sorted_hooks(&expected_hooks);

    if actual_hooks != expected_hooks {
        violations.push(Violation {
            field: format!("hooks.{name}"),
            expected: format!("{} hook(s)", expected_hooks.len()),
            actual: format!("{} hook(s)", actual_hooks.len()),
        });
    }
}
