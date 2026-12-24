use std::{
    env,
    fs::{self, File},
    io::{ErrorKind, Write},
    path::PathBuf,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use innterm::{Progress, accent, bold, prompt};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};

use crate::keychain::Keychain;

const CLIENT: &str = "innatical-cli";
const LIMIT: u64 = 4 << 20;
const SPARE: u64 = 60;

static KEYCHAIN: Keychain = Keychain::new("account");

struct Saved {
    url: String,
    email: String,
    secrets: Secrets,
}

#[derive(Clone, Serialize, Deserialize)]
struct Secrets {
    access_token: String,
    expires_at: u64,
    refresh_token: String,
}

/// What's in the file. Only who's signed in is readable without the keychain.
#[derive(Serialize, Deserialize)]
struct Kept {
    url: String,
    email: String,
    #[serde(flatten)]
    secrets: KeptSecrets,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum KeptSecrets {
    Sealed { sealed: String },
    Plain(Secrets),
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct Started {
    device_code: String,
    user_code: String,
    verification_uri_complete: String,
    expires_in: u64,
    interval: u64,
}

/// A token for innatical's API, for the components `inn` runs.
#[derive(Serialize)]
pub struct Token {
    pub url: String,
    pub token: String,
    pub email: String,
}

#[derive(Serialize, Deserialize)]
pub struct CloudServer {
    pub name: String,
    pub address: Option<String>,
    pub last_seen_at: Option<String>,
    pub can_visit: bool,
    pub organization: Option<Organization>,
}

#[derive(Serialize, Deserialize)]
pub struct Organization {
    pub name: String,
}

/// The innaticalID `inn` is signed in to.
pub struct Account {
    dir: PathBuf,
    agent: Agent,
}

enum Failure {
    Code(String),
    Other(anyhow::Error),
}

impl From<Failure> for anyhow::Error {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Code(code) => anyhow::anyhow!("innatical refused with {code}"),
            Failure::Other(error) => error,
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

fn signed_out() -> anyhow::Error {
    anyhow::anyhow!("you're not signed in. Sign in with: inn login")
}

impl Account {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let platform = match env::consts::OS {
            "macos" => "Macintosh",
            "windows" => "Windows",
            _ => "Linux",
        };
        let agent = Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .max_redirects(0)
            .user_agent(format!("innatical-cli/{} ({platform})", env!("CARGO_PKG_VERSION")))
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
            .build()
            .into();
        Self { dir: dir.into(), agent }
    }

    pub fn open() -> Result<Self> {
        let set = |name| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let base = if cfg!(windows) {
            set("APPDATA")
        } else {
            set("XDG_CONFIG_HOME").or_else(|| set("HOME").map(|home| home.join(".config")))
        };
        Ok(Self::new(base.context("couldn't find your home folder")?.join("innatical-cli")))
    }

    fn path(&self) -> PathBuf {
        self.dir.join("account.json")
    }

    fn kept(&self) -> Result<Option<Kept>> {
        let path = self.path();
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .with_context(|| format!("{} isn't readable", path.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("couldn't read {}", path.display())),
        }
    }

    /// None when nobody's signed in, or the keychain lost the key.
    fn read(&self) -> Result<Option<Saved>> {
        let Some(Kept { url, email, secrets }) = self.kept()? else {
            return Ok(None);
        };
        let secrets = match secrets {
            KeptSecrets::Plain(secrets) => secrets,
            KeptSecrets::Sealed { sealed } => match KEYCHAIN.open(&sealed)? {
                Some(plain) => serde_json::from_slice(&plain).context("the saved sign-in isn't readable")?,
                None => return Ok(None),
            },
        };
        Ok(Some(Saved { url, email, secrets }))
    }

    /// Returns why the keychain couldn't be used, when the sign-in had to be saved without it.
    fn save(&self, saved: &Saved) -> Result<Option<anyhow::Error>> {
        let (secrets, problem) = match KEYCHAIN.seal(&serde_json::to_vec(&saved.secrets)?) {
            Ok(sealed) => (KeptSecrets::Sealed { sealed }, None),
            Err(problem) => (KeptSecrets::Plain(saved.secrets.clone()), Some(problem)),
        };
        let saved = Kept {
            url: saved.url.clone(),
            email: saved.email.clone(),
            secrets,
        };
        let path = self.path();
        let staged = path.with_extension("json.new");
        let _ = fs::remove_file(&staged);
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options
            .open(&staged)
            .and_then(|mut file| {
                file.write_all(&serde_json::to_vec_pretty(&saved)?)?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&staged, &path))
            .with_context(|| format!("couldn't write {}", path.display()))?;
        Ok(problem)
    }

    /// Refresh tokens work once and using one twice signs the account out, so only one `inn` may refresh at a time.
    fn lock(&self) -> Result<File> {
        let mut folder = fs::DirBuilder::new();
        folder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder
            .create(&self.dir)
            // Windows only locks files opened for writing, not for appending.
            .and_then(|()| {
                File::options()
                    .create(true)
                    .write(true)
                    .truncate(false)
                    .open(self.dir.join("account.lock"))
            })
            .and_then(|file| file.lock().map(|()| file))
            .with_context(|| format!("couldn't use {}", self.dir.display()))
    }

    pub fn login(&self) -> Result<String> {
        let url = env::var("INNATICAL_API_URL").unwrap_or_else(|_| "https://api.innatical.com".into());
        let url = url.trim_end_matches('/').to_owned();
        if !url.starts_with("https://") && !url.starts_with("http://localhost:") {
            bail!("INNATICAL_API_URL has to start with https://");
        }
        let computer = computer();
        let name: String = format!("inn on {computer}").chars().take(64).collect();
        let started: Started = self.form(
            &format!("{url}/oauth2/device_authorization"),
            &[
                ("client_id", CLIENT),
                ("scope", "openid profile email"),
                ("device_name", name.trim()),
            ],
        )?;
        let page = &started.verification_uri_complete;
        innterm::step(format!("Approve this computer at {}", accent(page)));
        innterm::note(format!("Check that the page shows the code {}", bold(&started.user_code)));
        if prompt::interactive() {
            browse(page);
        }
        let waiting = Progress::start("Waiting for you to approve it");
        let deadline = now() + started.expires_in;
        let mut interval = started.interval.max(1);
        let tokens: Tokens = loop {
            thread::sleep(Duration::from_secs(interval));
            if now() >= deadline {
                bail!("the code expired. Run inn login again");
            }
            let fields = [
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", &started.device_code),
                ("client_id", CLIENT),
            ];
            match self.form(&format!("{url}/oauth2/token"), &fields) {
                Ok(tokens) => break tokens,
                Err(Failure::Code(code)) => match code.as_str() {
                    "authorization_pending" => {}
                    "slow_down" => interval += 5,
                    "access_denied" => bail!("you turned the sign-in down"),
                    "expired_token" => bail!("the code expired. Run inn login again"),
                    _ => return Err(Failure::Code(code).into()),
                },
                Err(Failure::Other(_)) => {}
            }
        };
        drop(waiting);
        let me: Value = self.get(&format!("{url}/cloud/me"), &tokens.access_token)?;
        let email = me["email"].as_str().unwrap_or_default().to_owned();
        let _lock = self.lock()?;
        if let Ok(Some(old)) = self.read() {
            self.revoke(&old);
        }
        let problem = self.save(&Saved {
            url,
            email: email.clone(),
            secrets: Secrets {
                access_token: tokens.access_token,
                expires_at: now() + tokens.expires_in,
                refresh_token: tokens.refresh_token.context("innatical didn't send a refresh token")?,
            },
        })?;
        if let Some(problem) = problem {
            innterm::warn(format!(
                "Couldn't use this computer's keychain, so your sign-in is saved unencrypted in {}. Anyone who can \
                 read that file can use your account. ({problem:#})",
                self.path().display()
            ));
        }
        Ok(email)
    }

    /// Signs out here even when innatical can't be reached, and says whether it was reached.
    pub fn logout(&self) -> Result<Option<bool>> {
        let _lock = self.lock()?;
        if self.kept()?.is_none() {
            return Ok(None);
        }
        let revoked = matches!(self.read(), Ok(Some(saved)) if self.revoke(&saved));
        fs::remove_file(self.path()).with_context(|| format!("couldn't remove {}", self.path().display()))?;
        KEYCHAIN.forget();
        Ok(Some(revoked))
    }

    fn revoke(&self, saved: &Saved) -> bool {
        let fields = [("client_id", CLIENT), ("token", saved.secrets.refresh_token.as_str())];
        self.agent
            .post(format!("{}/oauth2/revoke", saved.url))
            .send_form(fields)
            .is_ok_and(|reply| reply.status().is_success())
    }

    pub fn email(&self) -> Result<Option<String>> {
        Ok(self.kept()?.map(|kept| kept.email))
    }

    pub fn token(&self) -> Result<Token> {
        let current = |saved: Saved| Token {
            url: saved.url,
            token: saved.secrets.access_token,
            email: saved.email,
        };
        let saved = self.read()?.ok_or_else(signed_out)?;
        if saved.secrets.expires_at > now() + SPARE {
            return Ok(current(saved));
        }
        let _lock = self.lock()?;
        let mut saved = self.read()?.ok_or_else(signed_out)?;
        if saved.secrets.expires_at > now() + SPARE {
            return Ok(current(saved));
        }
        let fields = [
            ("grant_type", "refresh_token"),
            ("refresh_token", saved.secrets.refresh_token.as_str()),
            ("client_id", CLIENT),
        ];
        let tokens: Tokens = match self.form(&format!("{}/oauth2/token", saved.url), &fields) {
            Ok(tokens) => tokens,
            Err(Failure::Code(code)) if code == "invalid_grant" => {
                fs::remove_file(self.path()).ok();
                bail!("your sign-in ended. Sign in again with: inn login");
            }
            Err(failure) => return Err(failure.into()),
        };
        saved.secrets.access_token = tokens.access_token;
        saved.secrets.expires_at = now() + tokens.expires_in;
        if let Some(refresh_token) = tokens.refresh_token {
            saved.secrets.refresh_token = refresh_token;
        }
        self.save(&saved)?;
        Ok(current(saved))
    }

    pub fn servers(&self) -> Result<Vec<CloudServer>> {
        let Token { url, token, .. } = self.token()?;
        Ok(self.get(&format!("{url}/cloud/servers"), &token)?)
    }

    fn form<T: DeserializeOwned>(&self, url: &str, fields: &[(&str, &str)]) -> Result<T, Failure> {
        read(self.agent.post(url).send_form(fields.iter().copied()))
    }

    fn get<T: DeserializeOwned>(&self, url: &str, token: &str) -> Result<T, Failure> {
        read(self.agent.get(url).header("authorization", format!("Bearer {token}")).call())
    }
}

fn read<T: DeserializeOwned>(reply: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<T, Failure> {
    let other = Failure::Other;
    let mut reply = reply.map_err(|error| other(anyhow::Error::new(error).context("couldn't reach innatical")))?;
    let status = reply.status();
    let body = reply
        .body_mut()
        .with_config()
        .limit(LIMIT)
        .read_to_vec()
        .map_err(|error| other(anyhow::Error::new(error).context("innatical's answer was cut off")))?;
    if status.is_success() {
        return serde_json::from_slice(&body)
            .map_err(|error| other(anyhow::Error::new(error).context("innatical's answer isn't readable")));
    }
    let code = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|body| body["error"].as_str().map(str::to_owned));
    Err(match code.as_deref() {
        Some("rate_limited") => other(anyhow::anyhow!("too many attempts. Try again in 15 minutes")),
        Some("recovery_hold") => other(anyhow::anyhow!(
            "your account was just recovered, so new sign-ins can't reach servers for 48 hours"
        )),
        Some(code) => Failure::Code(code.into()),
        None => other(anyhow::anyhow!("innatical answered {status}")),
    })
}

fn computer() -> String {
    let command = if cfg!(target_os = "macos") {
        std::process::Command::new("scutil").args(["--get", "ComputerName"]).output()
    } else {
        std::process::Command::new("hostname").output()
    };
    let name = command
        .ok()
        .filter(|output| output.status.success())
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
        })
        .unwrap_or_default();
    match name.trim() {
        "" => "a computer".into(),
        name => name.into(),
    }
}

fn browse(page: &str) {
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        std::process::Command::new("explorer")
    } else if env::var_os("DISPLAY").is_some() || env::var_os("WAYLAND_DISPLAY").is_some() {
        std::process::Command::new("xdg-open")
    } else {
        return;
    };
    let _ = command
        .arg(page)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}
