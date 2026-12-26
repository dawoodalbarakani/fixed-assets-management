use std::{env, net::SocketAddr};

pub struct AppConfig {
    pub bind_addr: SocketAddr,
    pub database_url: String,
    pub database_max_connections: u32,
}

impl AppConfig {
    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        let bind_addr = env::var("EFAM_BIND_ADDR")
            .unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
            .parse()?;

        let database_url = env::var("EFAM_DATABASE_URL")
            .map_err(|_| "EFAM_DATABASE_URL must be set")?;

        if !(database_url.starts_with("postgres://")
            || database_url.starts_with("postgresql://")) {
            return Err("EFAM_DATABASE_URL must use a PostgreSQL URL".into());
        }

        let database_max_connections = env::var("EFAM_DATABASE_MAX_CONNECTIONS")
            .unwrap_or_else(|_| "10".to_owned())
            .parse::<u32>()?;

        if database_max_connections == 0 {
            return Err("EFAM_DATABASE_MAX_CONNECTIONS must be greater than zero".into());
        }

        Ok(Self {
            bind_addr,
            database_url,
            database_max_connections,
        })
    }
}
