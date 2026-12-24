use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use innterm::Progress;
use semver::{BuildMetadata, Version};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use ureq::{
    Agent, Body,
    http::Response,
    tls::{RootCerts, TlsConfig},
};

const TEXT_LIMIT: u64 = 16 << 20;

/// Finds and downloads releases on GitHub.
pub struct GitHub {
    web: String,
    api: String,
    agent: Agent,
}

#[derive(Debug)]
pub struct Release {
    pub version: Version,
    tag: String,
}

#[derive(Deserialize)]
struct Listed {
    tag_name: String,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

impl Default for GitHub {
    fn default() -> Self {
        Self::at("https://github.com", "https://api.github.com")
    }
}

impl Release {
    fn parse(tag: &str) -> Option<Self> {
        let mut version = Version::parse(tag.strip_prefix('v')?).ok()?;
        version.build = BuildMetadata::EMPTY;
        Some(Self { version, tag: tag.into() })
    }
}

impl GitHub {
    pub fn at(web: &str, api: &str) -> Self {
        let agent = Agent::config_builder()
            .https_only(web.starts_with("https:"))
            .timeout_connect(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .user_agent(concat!("innatical-cli/", env!("CARGO_PKG_VERSION")))
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
            .build()
            .into();
        Self {
            web: web.into(),
            api: api.into(),
            agent,
        }
    }

    /// The repository's latest release, or with `beta`, the highest version that has `asset`.
    pub fn newest(&self, repo: &str, asset: &str, beta: bool) -> Result<Option<Release>> {
        if beta { self.highest(repo, asset) } else { self.latest(repo) }
    }

    /// Reads where the latest release's page redirects to, since GitHub's API only allows 60 requests an hour.
    fn latest(&self, repo: &str) -> Result<Option<Release>> {
        let url = format!("{}/{repo}/releases/latest", self.web);
        let response = self.agent.get(&url).config().max_redirects(0).build().call()?;
        let status = response.status();
        if status == 404 {
            return Ok(None);
        }
        if !status.is_redirection() {
            bail!("{url} answered {status}");
        }
        let location = response.headers().get("location").and_then(|location| location.to_str().ok());
        let Some((_, tag)) = location.and_then(|location| location.split_once("/releases/tag/")) else {
            return Ok(None);
        };
        let tag = tag.replace("%2B", "+").replace("%2b", "+");
        let release = Release::parse(&tag).with_context(|| format!("{tag} isn't a version"))?;
        Ok(Some(release))
    }

    fn highest(&self, repo: &str, asset: &str) -> Result<Option<Release>> {
        let mut response = self.get(&format!("{}/repos/{repo}/releases?per_page=100", self.api))?;
        let body = response.body_mut().with_config().limit(TEXT_LIMIT).read_to_vec()?;
        let releases: Vec<Listed> = serde_json::from_slice(&body).context("GitHub's list of releases isn't readable")?;
        Ok(releases
            .iter()
            .filter(|release| !release.draft && release.assets.iter().any(|a| a.name == asset))
            .filter_map(|release| Release::parse(&release.tag_name))
            .max_by(|a, b| a.version.cmp_precedence(&b.version)))
    }

    /// Downloads a release's file to `to`, checked against the release's list of checksums.
    pub fn download(&self, repo: &str, release: &Release, asset: &str, checksums: &str, to: &Path, progress: &Progress) -> Result<()> {
        let folder = format!("{}/{repo}/releases/download/{}", self.web, release.tag.replace('+', "%2B"));
        let list = self
            .get(&format!("{folder}/{checksums}"))?
            .body_mut()
            .with_config()
            .limit(TEXT_LIMIT)
            .read_to_string()?;
        let expected = list
            .lines()
            .filter_map(|line| line.split_once(char::is_whitespace))
            .find(|(_, name)| name.trim_start().trim_start_matches('*') == asset)
            .map(|(sum, _)| sum.to_ascii_lowercase())
            .with_context(|| format!("{checksums} doesn't list {asset}"))?;

        let body = self.get(&format!("{folder}/{asset}"))?.into_body();
        let size = body.content_length().unwrap_or(0);
        let mut body = body.into_reader();
        let mut done = 0;
        let mut file = File::create(to).with_context(|| format!("couldn't write {}", to.display()))?;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 64 << 10];
        loop {
            let read = body.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hash.update(&buffer[..read]);
            file.write_all(&buffer[..read])?;
            done += read as u64;
            progress.set(done, size);
        }
        file.sync_all()?;
        let actual: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        if actual != expected {
            bail!("{asset} doesn't match its checksum");
        }
        Ok(())
    }

    fn get(&self, url: &str) -> Result<Response<Body>> {
        let response = self.agent.get(url).call()?;
        match response.status().as_u16() {
            200 => Ok(response),
            403 | 429 if url.starts_with(&self.api) && self.api != self.web => {
                bail!("GitHub is limiting requests from your network. Try again in an hour")
            }
            _ => bail!("{url} answered {}", response.status()),
        }
    }
}
