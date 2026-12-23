//! Shows everything innterm draws: `cargo run -p innterm --example tour`.

use std::{thread::sleep, time::Duration};

use anyhow::{Context, Result, anyhow};
use innterm::{Progress, Table, accent, bullet, dim, done, error, green, heading, next, note, problem, prompt, step, warn, yellow};

fn main() -> Result<()> {
    innterm::init("tour");
    heading("Messages");
    step("Building acme-editor");
    done(format!("Published {}", accent("1.2.0")));
    note("Beta users get this release too");
    warn("The certificate expires in 3 days");
    problem("The Windows build is missing");
    bullet("macOS, 12.4 MB");
    error(
        &Err::<(), _>(anyhow!("connection refused"))
            .context("couldn't reach the server")
            .unwrap_err(),
    );

    heading("Table");
    let mut table = Table::new(["App", "Version", "Status"]);
    table.row([&"editor", &"1.2.0", &green("live")]);
    table.row([&"player", &"0.9.1", &yellow("waiting")]);
    table.row([&"notes", &dim("none"), &dim("not published")]);
    table.print();

    heading("Progress");
    let progress = Progress::start("Looking for updates");
    sleep(Duration::from_millis(900));
    progress.done("Found an update");
    let progress = Progress::start("Downloading editor 1.2.0");
    for part in 0..=60 {
        progress.set(part * 200_000, 12_000_000);
        sleep(Duration::from_millis(25));
    }
    progress.done("Downloaded editor 1.2.0");

    if prompt::interactive() {
        heading("Questions");
        let channels = [
            ("stable", "Everyone gets it"),
            ("beta", "Testers get it first"),
            ("canary", "Only you get it"),
        ];
        prompt::choose("Which channel?", &channels)?;
        prompt::choose_many(
            "Which apps?",
            &[("editor", "Text editor"), ("player", "Music player"), ("notes", "Notes")],
        )?;
        prompt::ask("What's it called?", Some("acme-editor"))?;
        prompt::confirm("Publish it?", false)?;
    }
    next(format!("run {}", accent("inn list")));
    Ok(())
}
