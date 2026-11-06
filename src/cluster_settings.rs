use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct ClusterSettings {
    #[serde(default)]
    pub services: Vec<Service>,
}

#[derive(Debug, Deserialize)]
pub struct Service {
    pub name: String,
    pub cluster_ip: String,
    pub ports: Vec<ServicePort>,
}

#[derive(Debug, Deserialize)]
pub struct ServicePort {
    pub name: String,
    pub port: u16,
    pub protocol: String,
}

impl ClusterSettings {
    /// Generate Kubernetes service discovery env vars.
    /// Follows the standard {PREFIX}_SERVICE_HOST, {PREFIX}_PORT, etc. pattern.
    pub fn service_env_vars(&self) -> Vec<(String, String)> {
        let mut env = vec![];

        for service in &self.services {
            let prefix = service.name.to_uppercase().replace('-', "_");
            let ip = &service.cluster_ip;

            if let Some(primary) = service.ports.first() {
                let proto = &primary.protocol;
                let port = primary.port;

                env.push((format!("{prefix}_SERVICE_HOST"), ip.clone()));
                env.push((format!("{prefix}_SERVICE_PORT"), port.to_string()));
                env.push((
                    format!("{prefix}_PORT"),
                    format!("{proto}://{ip}:{port}"),
                ));
            }

            for sp in &service.ports {
                let proto = &sp.protocol;
                let port = sp.port;
                let port_name = sp.name.to_uppercase();
                let proto_upper = proto.to_uppercase();

                env.push((
                    format!("{prefix}_SERVICE_PORT_{port_name}"),
                    port.to_string(),
                ));
                env.push((
                    format!("{prefix}_PORT_{port}_{proto_upper}"),
                    format!("{proto}://{ip}:{port}"),
                ));
                env.push((
                    format!("{prefix}_PORT_{port}_{proto_upper}_PROTO"),
                    proto.clone(),
                ));
                env.push((
                    format!("{prefix}_PORT_{port}_{proto_upper}_PORT"),
                    port.to_string(),
                ));
                env.push((
                    format!("{prefix}_PORT_{port}_{proto_upper}_ADDR"),
                    ip.clone(),
                ));
            }
        }

        env
    }
}
