use serde::Deserialize;
use std::{collections::BTreeMap, net::SocketAddr, sync::OnceLock};

const PORTS: [u16; 7] = [8210, 8211, 8212, 8213, 8214, 8215, 8216];
static CONFIG: OnceLock<Deployment> = OnceLock::new();

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Deployment {
    #[serde(default)]
    services: BTreeMap<u16, Endpoint>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    listen: Option<SocketAddr>,
    connect: Option<SocketAddr>,
    web_url: Option<String>,
}

pub(super) fn configure() -> Result<(), String> {
    let mut config: Deployment = match std::env::var_os("RCS_DEPLOYMENT_FILE") {
        None => Deployment::default(),
        Some(path) => {
            let bytes = std::fs::read(&path)
                .map_err(|err| format!("Cannot open deployment file {:?}: {err}", path))?;
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
                .map_err(|err| format!("Invalid deployment file {:?}: {err}", path))?
        }
    };
    for (&port, service) in &mut config.services {
        if !PORTS.contains(&port) {
            return Err(format!("Unknown service key: {port}"));
        }
        if service.listen.is_some_and(|addr| addr.port() == 0) {
            return Err(format!("Service {port} needs a nonzero listen port"));
        }
        if service
            .connect
            .is_some_and(|addr| addr.port() == 0 || addr.ip().is_unspecified())
        {
            return Err(format!(
                "Service {port} needs a specific connect address and port"
            ));
        }
        if let Some(value) = &service.web_url {
            let url = reqwest::Url::parse(value)
                .map_err(|err| format!("Invalid web_url for {port}: {err}"))?;
            if !matches!(url.scheme(), "http" | "https")
                || !url.host_str().is_some_and(|host| {
                    host.bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b".-:[]".contains(&byte))
                })
                || !url.username().is_empty()
                || url.password().is_some()
                || url.path() != "/"
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(format!("web_url for {port} must be an HTTP(S) origin"));
            }
            service.web_url = Some(url.origin().ascii_serialization());
        }
    }
    CONFIG
        .set(config)
        .map_err(|_| "Deployment already configured".into())
}

fn endpoint(port: u16) -> Option<&'static Endpoint> {
    CONFIG.get()?.services.get(&port)
}

fn local(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

pub(super) fn listen(port: u16) -> SocketAddr {
    endpoint(port)
        .and_then(|entry| entry.listen)
        .unwrap_or_else(|| local(port))
}

pub(super) fn connect(port: u16) -> SocketAddr {
    endpoint(port)
        .and_then(|entry| entry.connect)
        .unwrap_or_else(|| {
            let listener = listen(port);
            if listener.ip().is_unspecified() {
                local(listener.port())
            } else {
                listener
            }
        })
}

fn web_url(port: u16) -> String {
    endpoint(port)
        .and_then(|entry| entry.web_url.as_deref())
        .map(|url| url.trim_end_matches('/').to_owned())
        .unwrap_or_else(|| format!("http://{}", connect(port)))
}

pub(super) fn allowed_origin(origin: &str) -> bool {
    PORTS.into_iter().any(|port| {
        let address = listen(port);
        origin == web_url(port)
            || (!address.ip().is_unspecified() && origin == format!("http://{address}"))
            || (address.ip().is_loopback()
                && origin == format!("http://localhost:{}", address.port()))
    })
}

pub(super) fn page(source: &str) -> String {
    // Replace the known origins in a single pass, so a configured port may reuse
    // another service's default port on a different host.
    const PREFIX: &str = "http://127.0.0.1:";
    let mut result = String::with_capacity(source.len());
    let mut remaining = source;
    while let Some((before, rest)) = remaining.split_once(PREFIX) {
        result.push_str(before);
        let port = rest.get(..4).and_then(|value| value.parse::<u16>().ok());
        if let Some(port) = port
            .filter(|port| PORTS.contains(port))
            .filter(|_| !rest.as_bytes().get(4).is_some_and(u8::is_ascii_digit))
        {
            result.push_str(&web_url(port));
            remaining = &rest[4..];
        } else {
            result.push_str(PREFIX);
            remaining = rest;
        }
    }
    result.push_str(remaining);
    let urls: BTreeMap<_, _> = PORTS
        .into_iter()
        .map(|port| (port, web_url(port)))
        .collect();
    let peers: BTreeMap<_, _> = PORTS
        .into_iter()
        .map(|port| (port, format!("http://{}", connect(port))))
        .collect();
    result
        .replace("__WORKBENCH_URLS__", &serde_json::to_string(&urls).unwrap())
        .replace(
            "__WORKBENCH_PEERS__",
            &serde_json::to_string(&peers).unwrap(),
        )
}
