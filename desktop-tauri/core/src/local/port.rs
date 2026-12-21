use std::net::TcpListener;

pub const DEFAULT_SERVER_PORT: u16 = 7480;

pub const FAILOVER_PORT_START: u16 = 7481;

pub const FAILOVER_PORT_END: u16 = 7499;

pub const FORBIDDEN_PORTS: &[u16] = &[
    5232, 5432, 6379, 8045, 8081, 8098, 8110, 9000, 9001, 18491, 18493, 18495, 18496, 18795, 18796,
    18797,
];

pub fn is_forbidden_port(port: u32) -> bool {
    FORBIDDEN_PORTS
        .iter()
        .any(|candidate| *candidate as u32 == port)
}

pub fn is_allowed_port(port: u32) -> bool {
    (1024..=65535).contains(&port) && !is_forbidden_port(port)
}

pub fn candidate_ports(preferred_port: Option<u32>) -> Vec<u16> {
    let mut candidates: Vec<u16> = Vec::new();
    let mut push = |port: u32| {
        if is_allowed_port(port) {
            let value = port as u16;
            if !candidates.contains(&value) {
                candidates.push(value);
            }
        }
    };
    if let Some(preferred) = preferred_port {
        push(preferred);
    }
    push(DEFAULT_SERVER_PORT as u32);
    let mut port = FAILOVER_PORT_START;
    while port <= FAILOVER_PORT_END {
        push(port as u32);
        port += 1;
    }
    candidates
}

pub trait PortProbe {
    fn is_port_free(&self, port: u16) -> bool;
}

pub struct StdPortProbe;

impl PortProbe for StdPortProbe {
    fn is_port_free(&self, port: u16) -> bool {
        is_port_free(port)
    }
}

pub fn is_port_free(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

pub fn is_port_free_number(port: u32) -> bool {
    if port == 0 || port > 65535 {
        return false;
    }
    is_port_free(port as u16)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortSelection {
    Free { port: u16 },
    NoFreePort { message: String },
}

impl PortSelection {
    pub fn code(&self) -> Option<&'static str> {
        match self {
            PortSelection::Free { .. } => None,
            PortSelection::NoFreePort { .. } => Some("no_free_port"),
        }
    }

    pub fn message(&self) -> Option<&str> {
        match self {
            PortSelection::Free { .. } => None,
            PortSelection::NoFreePort { message } => Some(message),
        }
    }

    pub fn port(&self) -> Option<u16> {
        match self {
            PortSelection::Free { port } => Some(*port),
            PortSelection::NoFreePort { .. } => None,
        }
    }
}

pub fn choose_port(preferred_port: Option<u32>, probe: &dyn PortProbe) -> PortSelection {
    for port in candidate_ports(preferred_port) {
        if probe.is_port_free(port) {
            return PortSelection::Free { port };
        }
    }
    PortSelection::NoFreePort {
        message: format!(
            "no free port available between {DEFAULT_SERVER_PORT} and {FAILOVER_PORT_END}"
        ),
    }
}

pub fn choose_port_with_std_probe(preferred_port: Option<u32>) -> PortSelection {
    choose_port(preferred_port, &StdPortProbe)
}
