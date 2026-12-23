use std::{
    collections::BTreeMap,
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use innterm::Progress;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::{components::Component, github::GitHub};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Installed {
    pub version: String,
    pub channel: String,
}

/// The folder components are installed in.
pub struct Store {
    dir: PathBuf,
    github: GitHub,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>, github: GitHub) -> Self {
        Self { dir: dir.into(), github }
    }

    pub fn open() -> Result<Self> {
        let set = |name| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let base = if cfg!(windows) {
            set("LOCALAPPDATA")
        } else {
            set("XDG_DATA_HOME").or_else(|| set("HOME").map(|home| home.join(".local/share")))
        };
        Ok(Self::new(
            base.context("couldn't find your home folder")?.join("inn"),
            GitHub::default(),
        ))
    }

    pub fn path(&self, component: &Component) -> PathBuf {
        self.dir
            .join("components")
            .join(format!("{}{}", component.id, env::consts::EXE_SUFFIX))
    }

    fn list_path(&self) -> PathBuf {
        self.dir.join("installed.json")
    }

    fn list(&self) -> Result<BTreeMap<String, Installed>> {
        let path = self.list_path();
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("{} isn't readable", path.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(error) => Err(error).with_context(|| format!("couldn't read {}", path.display())),
        }
    }

    fn save(&self, list: &BTreeMap<String, Installed>) -> Result<()> {
        let path = self.list_path();
        let staged = path.with_extension("json.new");
        fs::write(&staged, serde_json::to_vec_pretty(list)?)
            .and_then(|()| fs::rename(&staged, &path))
            .with_context(|| format!("couldn't write {}", path.display()))
    }

    pub fn installed(&self, component: &Component) -> Result<Option<Installed>> {
        Ok(self.list()?.remove(component.id).filter(|_| self.path(component).exists()))
    }

    /// Installs the newest release on `channel`, even if that's older than the one installed from another channel.
    pub fn add(&self, component: &Component, channel: &str) -> Result<Installed> {
        self.install(component, channel, None)?
            .with_context(|| format!("{} has no {channel} release for this computer", component.id))
    }

    /// Moves to a newer release on the channel it was installed from, if there is one.
    pub fn update(&self, component: &Component) -> Result<Option<Installed>> {
        let Some(installed) = self.installed(component)? else {
            bail!("{} isn't installed. Install it with: inn add {}", component.id, component.id);
        };
        self.install(component, &installed.channel, Some(&installed.version))
    }

    fn install(&self, component: &Component, channel: &str, current: Option<&str>) -> Result<Option<Installed>> {
        let path = self.path(component);
        fs::create_dir_all(path.parent().expect("components are in a folder"))?;
        let Some(version) = self.download(component, channel, current, &path)? else {
            return Ok(None);
        };
        let installed = Installed {
            version,
            channel: channel.into(),
        };
        let mut list = self.list()?;
        list.insert(component.id.into(), installed.clone());
        self.save(&list)?;
        Ok(Some(installed))
    }

    pub fn remove(&self, component: &Component) -> Result<bool> {
        let mut list = self.list()?;
        let listed = list.remove(component.id).is_some();
        let path = self.path(component);
        let existed = path.exists();
        if existed {
            fs::remove_file(&path).with_context(|| format!("couldn't remove {}", path.display()))?;
        }
        if listed {
            self.save(&list)?;
        }
        Ok(listed || existed)
    }

    /// Replaces the program at `path` with a newer stable release of `inn`, if there is one.
    pub fn update_self(&self, inn: &Component, current: &str, path: &Path) -> Result<Option<String>> {
        self.download(inn, "stable", Some(current), path)
    }

    fn download(&self, component: &Component, channel: &str, current: Option<&str>, to: &Path) -> Result<Option<String>> {
        let id = component.id;
        let Some(asset) = component.asset() else {
            bail!("{id} isn't available for {} on {}", env::consts::OS, env::consts::ARCH);
        };
        let beta = channel == "beta";
        let checking = Progress::start(format!("Checking {id}"));
        let found = self
            .github
            .newest(component.repo, asset, beta)
            .with_context(|| format!("couldn't check for {id}"))?;
        drop(checking);
        let Some(release) = found else {
            match beta {
                true => bail!("{id} has no releases yet"),
                false => bail!("{id} has no stable release yet. Try the beta with: inn add {id} --beta"),
            }
        };
        if let Some(current) = current.and_then(|current| Version::parse(current).ok())
            && release.version.cmp_precedence(&current).is_le()
        {
            return Ok(None);
        }
        let version = release.version.to_string();
        let progress = Progress::start(format!("Downloading {id} {version}"));
        let staged = sibling(to, &format!("new-{}", std::process::id()));
        let placed = self
            .github
            .download(component.repo, &release, asset, component.checksums, &staged, &progress)
            .with_context(|| format!("couldn't download {id} {version}"))
            .and_then(|()| put(&staged, to).with_context(|| format!("couldn't replace {}", to.display())));
        if placed.is_err() {
            let _ = fs::remove_file(&staged);
        }
        placed.map(|()| Some(version))
    }
}

fn put(staged: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(staged, fs::Permissions::from_mode(0o755))?;
    }
    // Windows can rename a running program but not overwrite it.
    if cfg!(windows) && to.exists() {
        let old = sibling(to, "old");
        let _ = fs::remove_file(&old);
        fs::rename(to, &old)?;
        return fs::rename(staged, to).inspect_err(|_| {
            let _ = fs::rename(&old, to);
        });
    }
    fs::rename(staged, to)
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{suffix}"));
    path.with_file_name(name)
}
