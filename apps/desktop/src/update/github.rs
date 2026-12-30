use reqwest::{StatusCode, Url, redirect::Policy};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{env::consts, time::Duration};

const LATEST: &str = "https://api.github.com/repos/tejeshdevdas-py/MangoSnip/releases/latest";
const DOWNLOADS: &str = "https://github.com/tejeshdevdas-py/MangoSnip/releases/download";
pub(super) const MAX_ASSET: usize = 64 * 1024 * 1024;
const INVALID: &str = "Could not verify the GitHub release.";
const NETWORK: &str = "Could not reach GitHub. Try again later.";

#[derive(Clone)]
pub(super) struct Release {
    pub(super) version: Version,
    url: String,
    size: usize,
    digest: String,
}

#[derive(Deserialize)]
struct Metadata {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    browser_download_url: String,
    size: usize,
    digest: Option<String>,
}

fn desktop_asset(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("MangoSnip-windows-x64.exe"),
        ("macos", "aarch64") => Some("MangoSnip-macos-arm64.tar.gz"),
        ("linux", "x86_64") => Some("MangoSnip-linux-x64.tar.gz"),
        _ => None,
    }
}

fn select(json: &[u8], current: &str, name: &str) -> Result<Option<Release>, String> {
    let data: Metadata = serde_json::from_slice(json).map_err(|_| INVALID)?;
    let version =
        Version::parse(data.tag_name.strip_prefix('v').ok_or(INVALID)?).map_err(|_| INVALID)?;
    let installed = Version::parse(current).map_err(|_| INVALID)?;
    if data.draft
        || data.prerelease
        || !version.pre.is_empty()
        || !version.cmp_precedence(&installed).is_gt()
    {
        return Ok(None);
    }
    let mut matching = data.assets.into_iter().filter(|a| a.name == name);
    let asset = matching
        .next()
        .ok_or("This release has no update for your computer.")?;
    let url = format!("{DOWNLOADS}/v{version}/{name}");
    let digest = asset.digest.ok_or(INVALID)?;
    if matching.next().is_some()
        || asset.state != "uploaded"
        || asset.browser_download_url != url
        || !(1..=MAX_ASSET).contains(&asset.size)
        || !digest
            .strip_prefix("sha256:")
            .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err(INVALID.into());
    }
    Ok(Some(Release {
        version,
        url,
        size: asset.size,
        digest,
    }))
}

fn asset_host(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
        )
}

async fn get(url: &str, limit: usize, redirects: Policy, seconds: u64) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("MangoSnip/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .referer(false)
        .redirect(redirects)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(seconds))
        .build()
        .map_err(|_| NETWORK)?;
    let mut response = client.get(url).send().await.map_err(|_| NETWORK)?;
    if response.status() != StatusCode::OK {
        return Err("GitHub could not provide the update. Try again later.".into());
    }
    let size = response.content_length().unwrap_or(0);
    if size > limit as u64 {
        return Err(INVALID.into());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if chunk.len() > limit - bytes.len() {
            return Err(INVALID.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) async fn check(current: &str) -> Result<Option<Release>, String> {
    let name = desktop_asset(consts::OS, consts::ARCH)
        .ok_or("Automatic updates are unavailable on this platform.")?;
    let json = get(LATEST, 1024 * 1024, Policy::none(), 30).await?;
    select(&json, current, name)
}

impl Release {
    #[cfg(test)]
    pub(super) fn fixture(bytes: &[u8]) -> Self {
        Self {
            version: Version::new(1, 2, 3),
            url: String::new(),
            size: bytes.len(),
            digest: format!("sha256:{:x}", Sha256::digest(bytes)),
        }
    }

    pub(super) fn verify(&self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() != self.size
            || !self
                .digest
                .eq_ignore_ascii_case(&format!("sha256:{:x}", Sha256::digest(bytes)))
        {
            return Err("The update failed verification. Try downloading it again.".into());
        }
        Ok(())
    }
}

pub(super) async fn download(release: &Release) -> Result<Vec<u8>, String> {
    let redirects = Policy::custom(|attempt| {
        if attempt.previous().len() <= 3 && asset_host(attempt.url()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    let bytes = get(&release.url, release.size, redirects, 180).await?;
    release.verify(&bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn metadata() -> Value {
        let assets: Vec<_> = [
            "MangoSnip-Server-windows-x64.exe",
            "MangoSnip-linux-x64.tar.gz",
            "MangoSnip-macos-arm64.tar.gz",
            "MangoSnip-windows-x64.exe",
        ]
        .into_iter()
        .map(|name| {
            json!({
                "name": name, "state": "uploaded", "size": 3,
                "browser_download_url": format!("{DOWNLOADS}/v0.2.10/{name}"),
                "digest": "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
            })
        })
        .collect();
        json!({"tag_name":"v0.2.10", "draft":false, "prerelease":false, "assets":assets})
    }

    #[test]
    fn selects_only_the_desktop_package_and_checks_its_bytes() {
        let json = metadata().to_string();
        for (os, arch) in [
            ("windows", "x86_64"),
            ("macos", "aarch64"),
            ("linux", "x86_64"),
        ] {
            let name = desktop_asset(os, arch).unwrap();
            let release = select(json.as_bytes(), "0.2.9", name).unwrap().unwrap();
            assert_eq!(release.url, format!("{DOWNLOADS}/v0.2.10/{name}"));
            assert!(!release.url.contains("Server"));
            release.verify(b"abc").unwrap();
            assert!(release.verify(b"abd").is_err());
            assert!(release.verify(b"ab").is_err());
        }
        assert!(desktop_asset("windows", "aarch64").is_none());
    }

    #[test]
    fn ignores_old_and_unpublished_releases() {
        let name = desktop_asset("windows", "x86_64").unwrap();
        for current in ["0.2.10", "0.2.10+local", "0.3.0"] {
            assert!(
                select(metadata().to_string().as_bytes(), current, name)
                    .unwrap()
                    .is_none()
            );
        }
        for (field, value) in [
            ("draft", json!(true)),
            ("prerelease", json!(true)),
            ("tag_name", json!("v0.2.10-rc.1")),
        ] {
            let mut data = metadata();
            data[field] = value;
            assert!(
                select(data.to_string().as_bytes(), "0.2.9", name)
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn rejects_missing_or_inconsistent_asset_metadata() {
        let name = desktop_asset("windows", "x86_64").unwrap();
        for (field, value) in [
            ("digest", Value::Null),
            ("digest", json!("sha256:abc")),
            ("size", json!(0)),
            ("size", json!(MAX_ASSET + 1)),
            ("state", json!("open")),
            ("name", json!("MangoSnip-Server-windows-x64.exe")),
            ("browser_download_url", json!("https://example.com/app.exe")),
        ] {
            let mut data = metadata();
            data["assets"][3][field] = value;
            assert!(select(data.to_string().as_bytes(), "0.2.9", name).is_err());
        }
        assert!(select(b"{}", "0.2.9", name).is_err());
    }

    #[test]
    fn redirects_stay_on_github_asset_hosts() {
        assert!(asset_host(
            &Url::parse("https://release-assets.githubusercontent.com/asset").unwrap()
        ));
        for url in [
            "http://objects.githubusercontent.com/file",
            "https://objects.githubusercontent.com.example.org/file",
            "https://user@release-assets.githubusercontent.com/file",
            "https://objects.githubusercontent.com:8443/file",
        ] {
            assert!(!asset_host(&Url::parse(url).unwrap()));
        }
    }
}
