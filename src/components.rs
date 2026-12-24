use anyhow::{Result, bail};

pub struct Component {
    pub id: &'static str,
    pub about: &'static str,
    /// The GitHub repository it's released in.
    pub repo: &'static str,
    /// The release file with its builds' SHA-256 checksums.
    pub checksums: &'static str,
    /// Each build's OS, architecture and file name.
    pub builds: &'static [(&'static str, &'static str, &'static str)],
    /// The program name it's started with, which it shows in its help.
    pub program: &'static str,
    /// Arguments that go before the ones it's given.
    pub args: &'static [&'static str],
}

pub const INNATICAL_CLI: Component = Component {
    id: "inn",
    about: "This tool",
    repo: "innatical/cli",
    checksums: "SHA256SUMS",
    builds: &[
        ("macos", "aarch64", "inn-macos-universal"),
        ("macos", "x86_64", "inn-macos-universal"),
        ("linux", "aarch64", "inn-linux-aarch64"),
        ("linux", "x86_64", "inn-linux-x86_64"),
        ("windows", "x86_64", "inn-windows-x86_64.exe"),
    ],
    program: "inn",
    args: &[],
};

pub const COMPONENTS: &[Component] = &[
    Component {
        id: "os",
        about: "Manage innaticalOS servers and what runs on them, and build apps for them",
        repo: "innatical/os",
        checksums: "innos-cli-SHA256SUMS",
        builds: &[
            ("macos", "aarch64", "innos-cli-macos-aarch64"),
            ("macos", "x86_64", "innos-cli-macos-x86_64"),
            ("linux", "aarch64", "innos-cli-linux-aarch64"),
            ("linux", "x86_64", "innos-cli-linux-x86_64"),
        ],
        program: "inn",
        args: &["os"],
    },
    Component {
        id: "ship",
        about: "Sign, publish and roll back releases of self-updating apps",
        repo: "innatical/ship",
        checksums: "SHA256SUMS",
        builds: &[
            ("macos", "aarch64", "innship-macos-universal"),
            ("macos", "x86_64", "innship-macos-universal"),
            ("linux", "aarch64", "innship-linux-aarch64"),
            ("linux", "x86_64", "innship-linux-x86_64"),
            ("windows", "x86_64", "innship-windows-x86_64.exe"),
        ],
        program: "inn ship",
        args: &[],
    },
];

pub fn find(id: &str) -> Result<&'static Component> {
    match COMPONENTS.iter().find(|component| component.id == id) {
        Some(component) => Ok(component),
        None => bail!("there's no {id:?} component. See what there is with: inn list"),
    }
}

impl Component {
    pub fn asset(&self) -> Option<&'static str> {
        self.builds
            .iter()
            .find(|(os, arch, _)| *os == std::env::consts::OS && *arch == std::env::consts::ARCH)
            .map(|(_, _, asset)| *asset)
    }
}
