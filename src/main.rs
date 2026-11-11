use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use std::thread;

use inotify::{Inotify, WatchMask};
use log::{error, info};

use manifest_enforcer::enforcer::Enforcer;
use manifest_enforcer::initdata::ParsedInitData;

const INITDATA_PATH: &str = "/run/confidential-containers/initdata/initdata.toml";
const BUNDLE_DIR: &str = "/run/kata-containers";

fn wait_for_path(path: &Path) {
    while !path.exists() {
        thread::sleep(Duration::from_millis(100));
    }
    info!("found {}", path.display());
}

fn spawn_enforce(enforcer: &Arc<Enforcer>, bundle_dir: PathBuf) {
    let enforcer = Arc::clone(enforcer);
    thread::spawn(move || {
        enforce(&enforcer, &bundle_dir);
    });
}

fn enforce(enforcer: &Enforcer, bundle_dir: &Path) {
    let config_path = bundle_dir.join("config.json");
    wait_for_path(&config_path);
    let config_path = &config_path;
    let Ok(config) = std::fs::read_to_string(config_path)
        .map_err(|e| e.to_string())
        .and_then(|c| serde_json::from_str::<oci_spec::runtime::Spec>(&c).map_err(|e| e.to_string()))
        .inspect_err(|e| error!("failed to load {}: {e}", config_path.display()))
    else {
        return;
    };

    let name = config
        .annotations()
        .as_ref()
        .and_then(|a| a.get("io.kubernetes.cri.container-name"))
        .cloned()
        .unwrap_or_else(|| "<unknown>".into());

    let violations = enforcer.validate(&config);

    if violations.is_empty() {
        info!("container \"{name}\": PASS");
    } else {
        error!("container \"{name}\": {} violation(s):", violations.len());
        for v in &violations {
            error!("  {v}");
        }
        kill_kata_agent();
    }
}

/// A hack for stopping the guest. We will probably have an API
/// between the Kata Agent and the enforcer in the future.
fn kill_kata_agent() {
    error!("killing kata agent due to policy violations");
    // kata-agent is typically PID 1 inside the guest VM
    unsafe {
        libc::kill(1, libc::SIGKILL);
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .format(|buf, record| {
            use std::io::Write;
            writeln!(buf, "[manifest-enforcer] {} {}", record.level(), record.args())
        })
        .init();

    info!("starting");

    // wait for init-data
    let initdata_path = Path::new(INITDATA_PATH);
    wait_for_path(initdata_path);

    let parsed = ParsedInitData::from_file(initdata_path)
        .unwrap_or_else(|e| panic!("failed to parse init-data: {e}"));
    info!("loaded init-data");

    let enforcer = Arc::new(Enforcer::new(
        parsed.pod_spec,
        parsed.cluster_settings,
        parsed.oci_settings,
    ));

    // watch for new container bundles
    let bundle_dir = Path::new(BUNDLE_DIR);
    wait_for_path(bundle_dir);

    let mut inotify = Inotify::init().expect("failed to init inotify");
    inotify
        .watches()
        .add(bundle_dir, WatchMask::CREATE)
        .expect("failed to add inotify watch");

    // validate any config.json files that already exist
    if let Ok(entries) = std::fs::read_dir(bundle_dir) {
        for entry in entries.flatten() {
            spawn_enforce(&enforcer, entry.path());
        }
    }

    info!("watching {}", bundle_dir.display());

    let mut buf = [0; 4096];
    loop {
        let events = match inotify.read_events_blocking(&mut buf) {
            Ok(e) => e,
            Err(e) => {
                error!("inotify read error: {e}");
                continue;
            }
        };

        for event in events {
            if let Some(name) = event.name {
                spawn_enforce(&enforcer, bundle_dir.join(name));
            }
        }
    }
}
