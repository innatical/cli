use std::{
    env,
    ffi::OsString,
    path::Path,
    process::{Command, ExitCode},
};

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use inn::{
    components::{COMPONENTS, Component, INN, find},
    store::Store,
};
use innterm::{Table, accent, dim, done, green, prompt};

/// innatical's command line. Add a component for each product you use.
#[derive(Parser)]
#[command(name = "inn", version, arg_required_else_help = true, styles = innterm::styles())]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Installs components, or reinstalls them at their newest release
    Add {
        /// Asks which ones when none are named
        components: Vec<String>,
        /// Follows pre-releases too
        #[arg(long)]
        beta: bool,
    },
    /// Removes components
    Remove {
        #[arg(required = true)]
        components: Vec<String>,
    },
    /// Updates inn and every installed component, or only the ones named
    Update { components: Vec<String> },
    /// Shows every component and which ones are installed
    List,
    #[command(hide = true)]
    Version,
    #[command(external_subcommand)]
    Run(Vec<OsString>),
}

fn main() -> ExitCode {
    innterm::init(INN.id);
    let mut help = format!("{}\n", innterm::bold("Components:"));
    for component in COMPONENTS {
        help += &format!("  {}{}\n", accent(format!("{:<8}", component.id)), component.about);
    }
    help += &format!("\nRun one with {}, like {}.", accent("inn <component>"), accent("inn os help"));
    let matches = Cli::command().after_help(help).get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
    match run(cli.command) {
        Ok(code) => code,
        Err(error) => {
            innterm::error(&error);
            ExitCode::FAILURE
        }
    }
}

fn run(command: Commands) -> Result<ExitCode> {
    let store = Store::open()?;
    match command {
        Commands::Add { components, beta } => {
            let components = match components.is_empty() {
                true => pick(&store)?,
                false => components.iter().map(|id| find(id)).collect::<Result<_>>()?,
            };
            for component in components {
                add(&store, component, if beta { "beta" } else { "stable" })?;
            }
        }
        Commands::Remove { components } => {
            let components = components.iter().map(|id| find(id)).collect::<Result<Vec<_>>>()?;
            for component in components {
                match store.remove(component)? {
                    true => done(format!("Removed {}", component.id)),
                    false => done(format!("{} isn't installed", component.id)),
                }
            }
        }
        Commands::Update { components } => return update(&store, &components),
        Commands::List => {
            let mut table = Table::new(["Component", "Version", "About"]);
            for component in COMPONENTS {
                let version = match store.installed(component)? {
                    Some(installed) if installed.channel == "stable" => green(installed.version).to_string(),
                    Some(installed) => format!("{} {}", green(installed.version), dim(installed.channel)),
                    None if component.asset().is_none() => dim("not for this computer").to_string(),
                    None => dim("not installed").to_string(),
                };
                table.row([&component.id, &version, &component.about]);
            }
            table.print();
        }
        Commands::Version => println!("{}", env!("CARGO_PKG_VERSION")),
        Commands::Run(args) => {
            let id = args[0].to_string_lossy();
            let Some(component) = COMPONENTS.iter().find(|component| component.id == id) else {
                bail!("there's no `inn {id}` command. See: inn help");
            };
            if store.installed(component)?.is_none() {
                offer(&store, component)?;
            }
            return start(component, &store.path(component), &args[1..]);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn add(store: &Store, component: &Component, channel: &str) -> Result<()> {
    let installed = store.add(component, channel)?;
    let command = format!("inn {}", component.id);
    done(format!(
        "Installed {} {}. Run it with {}",
        component.id,
        installed.version,
        accent(command)
    ));
    Ok(())
}

fn pick(store: &Store) -> Result<Vec<&'static Component>> {
    if !prompt::interactive() {
        bail!("say which components to add. See what there is with: inn list");
    }
    let mut missing = Vec::new();
    for component in COMPONENTS.iter().filter(|component| component.asset().is_some()) {
        if store.installed(component)?.is_none() {
            missing.push(component);
        }
    }
    if missing.is_empty() {
        done("Every component is already installed");
        return Ok(missing);
    }
    let options: Vec<_> = missing.iter().map(|component| (component.id, component.about)).collect();
    let picked = prompt::choose_many("Which components do you want?", &options)?;
    Ok(picked.into_iter().map(|index| missing[index]).collect())
}

fn offer(store: &Store, component: &Component) -> Result<()> {
    let id = component.id;
    if !prompt::interactive() || !prompt::confirm(&format!("{id} isn't installed. Install it now?"), true)? {
        bail!("{id} isn't installed. Install it with: inn add {id}");
    }
    add(store, component, "stable")
}

fn update(store: &Store, ids: &[String]) -> Result<ExitCode> {
    let mut components = Vec::new();
    for id in ids.iter().filter(|id| *id != INN.id) {
        components.push(find(id)?);
    }
    if ids.is_empty() {
        for component in COMPONENTS {
            if store.installed(component)?.is_some() {
                components.push(component);
            }
        }
    }
    let mut code = ExitCode::SUCCESS;
    let mut report = |id: &str, updated: Result<Option<String>>| match updated {
        Ok(Some(version)) => done(format!("Updated {id} to {version}")),
        Ok(None) => done(format!("{id} is up to date")),
        Err(error) => {
            innterm::error(&error);
            code = ExitCode::FAILURE;
        }
    };
    if (ids.is_empty() || ids.iter().any(|id| id == INN.id)) && !cfg!(debug_assertions) {
        let path = env::current_exe()
            .and_then(|path| path.canonicalize())
            .context("couldn't find inn itself")?;
        if path.components().any(|part| part.as_os_str() == "Cellar") {
            innterm::note(format!(
                "inn came from Homebrew, so update it with {}",
                accent("brew upgrade innatical/tap/cli")
            ));
        } else {
            report(INN.id, store.update_self(&INN, env!("CARGO_PKG_VERSION"), &path));
        }
    }
    for component in components {
        report(component.id, store.update(component).map(|updated| updated.map(|i| i.version)));
    }
    Ok(code)
}

fn start(component: &Component, path: &Path, args: &[OsString]) -> Result<ExitCode> {
    let mut command = Command::new(path);
    command.args(component.args).args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.arg0(component.program).exec();
        Err(error).with_context(|| format!("couldn't run {}", path.display()))
    }
    #[cfg(not(unix))]
    {
        let status = command.status().with_context(|| format!("couldn't run {}", path.display()))?;
        Ok(ExitCode::from(status.code().and_then(|code| u8::try_from(code).ok()).unwrap_or(1)))
    }
}
