use std::path::{Path, PathBuf};
use std::time::Duration;
use std::thread;

use inotify::{Inotify, WatchMask};
use log::{error, info};

use manifest_enforcer::enforcer::Enforcer;
use manifest_enforcer::initdata::ParsedInitData;
use manifest_enforcer::meta_store::MetaStore;

const INITDATA_PATH: &str = "/run/confidential-containers/initdata/initdata.toml";
const META_STORE_PATH: &str = "/run/kata-containers/image/meta_store.json";
const BUNDLE_DIR: &str = "/run/kata-containers";

fn wait_for_file(path: &Path) {
    while !path.exists() {
        thread::sleep(Duration::from_millis(100));
    }
    info!("found {}", path.display());
}

fn load_meta_store(path: &Path) -> MetaStore {
    let contents = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    serde_json::from_str(&contents)
        .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()))
}

fn find_config_json(bundle_dir: &Path) -> Option<PathBuf> {
    let config_path = bundle_dir.join("config.json");
    config_path.exists().then_some(config_path)
}

fn enforce(enforcer: &Enforcer, config_path: &Path) {
    let contents = match std::fs::read_to_string(config_path) {
        Ok(c) => c,
        Err(e) => {
            error!("failed to read {}: {e}", config_path.display());
            return;
        }
    };

    let config: oci_spec::runtime::Spec = match serde_json::from_str(&contents) {
        Ok(s) => s,
        Err(e) => {
            error!("failed to parse {}: {e}", config_path.display());
            return;
        }
    };

    let violations = enforcer.validate(&config);

    if violations.is_empty() {
        info!("PASS: {}", config_path.display());
    } else {
        error!("VIOLATIONS in {}:", config_path.display());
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
        .init();

    info!("manifest-enforcer starting");

    // wait for init-data
    let initdata_path = Path::new(INITDATA_PATH);
    wait_for_file(initdata_path);

    let parsed = ParsedInitData::from_file(initdata_path)
        .unwrap_or_else(|e| panic!("failed to parse init-data: {e}"));
    info!("loaded init-data");

    // wait for meta store (image configs from guest-pull)
    let meta_store_path = Path::new(META_STORE_PATH);
    wait_for_file(meta_store_path);

    let meta_store = load_meta_store(meta_store_path);
    info!("loaded meta store");

    let enforcer = Enforcer::new(
        parsed.pod_spec,
        Box::new(meta_store),
        parsed.cluster_settings,
        parsed.oci_settings,
    );

    // watch for new container bundles
    let bundle_dir = Path::new(BUNDLE_DIR);
    wait_for_file(bundle_dir);

    // validate any config.json files that already exist
    if let Ok(entries) = std::fs::read_dir(bundle_dir) {
        for entry in entries.flatten() {
            if let Some(config_path) = find_config_json(&entry.path()) {
                enforce(&enforcer, &config_path);
            }
        }
    }

    // watch for new containers 
    let mut inotify = Inotify::init().expect("failed to init inotify");
    inotify
        .watches()
        .add(bundle_dir, WatchMask::CREATE)
        .expect("failed to add inotify watch");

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
                let new_bundle = bundle_dir.join(name);
                // config.json may not exist yet, poll briefly
                for _ in 0..50 {
                    if let Some(config_path) = find_config_json(&new_bundle) {
                        enforce(&enforcer, &config_path);
                        break;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
}
