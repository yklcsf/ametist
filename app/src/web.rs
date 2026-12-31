use std::time::Duration;

use ureq::{
    Agent,
    config::ConfigBuilder,
    tls::{RootCerts, TlsConfig, TlsProvider},
    typestate::AgentScope,
};

const PATIENCE: Duration = Duration::from_secs(30);

/// Connections secured by Windows itself.
pub fn agent(more: impl FnOnce(ConfigBuilder<AgentScope>) -> ConfigBuilder<AgentScope>) -> Agent {
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    let config =
        Agent::config_builder().tls_config(tls).timeout_connect(Some(PATIENCE)).timeout_recv_response(Some(PATIENCE));
    more(config).build().into()
}
