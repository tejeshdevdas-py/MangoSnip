use crate::{ApiError, Result};
use std::{env, ffi::OsString, net::SocketAddr, path::PathBuf, str::FromStr};
use url::Url;

/// Serve one origin only. Never construct external URLs from Host or forwarding headers.
#[derive(Clone, Debug)]
pub struct Config {
    pub data_dir: PathBuf,
    pub bind: SocketAddr,
    pub public_url: String,
    pub allow_guests: bool,
    pub max_bytes: usize,
    pub max_pixels: u64,
    pub max_storage: u64,
    pub retention_secs: i64,
    pub session_secs: i64,
    pub mutations_per_minute: u32,
    pub trust_proxy: bool,
}

fn variable(suffix: &str) -> Option<(String, OsString)> {
    ["MANGOSNIP", "LUMENSHOT"].into_iter().find_map(|prefix| {
        let name = format!("{prefix}_{suffix}");
        env::var_os(&name).map(|value| (name, value))
    })
}

fn setting<T: FromStr>(suffix: &str, fallback: T) -> Result<T> {
    let Some((name, value)) = variable(suffix) else {
        return Ok(fallback);
    };
    value
        .to_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| ApiError::bad(format!("Invalid {name}.")))
}

impl Config {
    pub fn local(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            bind: SocketAddr::from(([127, 0, 0, 1], 8787)),
            public_url: "http://127.0.0.1:8787".into(),
            allow_guests: true,
            max_bytes: 20 * 1024 * 1024,
            max_pixels: 40_000_000,
            max_storage: 5 * 1024 * 1024 * 1024,
            retention_secs: 0,
            session_secs: 7 * 24 * 60 * 60,
            mutations_per_minute: 60,
            trust_proxy: false,
        }
    }
    pub fn from_env() -> Result<Self> {
        let dir = variable("DATA_DIR")
            .map(|(_, path)| PathBuf::from(path))
            .unwrap_or_else(|| PathBuf::from("data"));
        let mut c = Self::local(dir);
        c.bind = setting("BIND", c.bind)?;
        let local = format!("http://{}", c.bind);
        c.public_url = setting("PUBLIC_URL", local)?;
        c.trust_proxy = setting("TRUST_PROXY", false)?;
        c.allow_guests = setting(
            "ALLOW_GUESTS",
            c.bind.ip().is_loopback() && c.public_url.starts_with("http://"),
        )?;
        c.max_bytes = setting("MAX_BYTES", c.max_bytes)?;
        c.max_pixels = setting("MAX_PIXELS", c.max_pixels)?;
        c.max_storage = setting("MAX_STORAGE", c.max_storage)?;
        c.retention_secs = setting("RETENTION_SECS", c.retention_secs)?;
        c.session_secs = setting("SESSION_SECS", c.session_secs)?;
        c.mutations_per_minute = setting("MUTATIONS_PER_MINUTE", c.mutations_per_minute)?;
        c.validate()?;
        Ok(c)
    }
    pub(crate) fn validate(&mut self) -> Result<()> {
        let invalid = || {
            ApiError::bad(
                "Set MANGOSNIP_PUBLIC_URL to an HTTPS origin or a loopback HTTP address, with no path or credentials.",
            )
        };
        let url = Url::parse(&self.public_url).map_err(|_| invalid())?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !(url.scheme() == "https"
            || (url.scheme() == "http" && local && self.bind.ip().is_loopback()))
            || url.host().is_none()
            || url.port() == Some(0)
            || self.bind.port() == 0
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(invalid());
        }
        self.public_url = url.origin().ascii_serialization();
        if self.trust_proxy && url.scheme() != "https" {
            return Err(ApiError::bad("Proxy mode requires a public HTTPS origin."));
        }
        if !(1..=128 * 1024 * 1024).contains(&self.max_bytes)
            || !(1..=100_000_000).contains(&self.max_pixels)
            || !(1..=i64::MAX as u64).contains(&self.max_storage)
            || !(0..=315_576_000).contains(&self.retention_secs)
            || !(1..=31_557_600).contains(&self.session_secs)
            || self.mutations_per_minute == 0
            || self.data_dir.as_os_str().is_empty()
        {
            return Err(ApiError::bad(
                "Invalid size, lifetime or rate setting. See docs/operations.md.",
            ));
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_origins() {
        let mut config = Config::local("test".into());
        for url in [
            "http://example.test",
            "https://u:p@site.test",
            "https://site.test/a",
            "https://site.test/?a",
            "https://site.test/#a",
            "file:///tmp",
        ] {
            config.public_url = url.into();
            assert!(config.validate().is_err(), "{url}");
        }
        config.public_url = "https://SHOTS.example.org:443/".into();
        config.validate().unwrap();
        assert_eq!(config.public_url, "https://shots.example.org");
        config.bind = "0.0.0.0:8787".parse().unwrap();
        config.public_url = "http://127.0.0.1:8787".into();
        assert!(config.validate().is_err());
    }
}
