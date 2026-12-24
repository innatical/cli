use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex},
    thread,
};

use serde_json::{Value, json};

#[derive(Default)]
struct World {
    polls: u32,
    refreshes: u32,
    ended: bool,
    revoked: Vec<String>,
    lasts: u64,
}

/// Plays innatical's API. Refresh tokens work once, like the real ones.
fn answer(path: &str, authorization: &str, body: &str, world: &mut World) -> (u16, Value) {
    let field = |name: &str| {
        body.split('&')
            .find_map(|part| part.strip_prefix(&format!("{name}=")))
            .unwrap_or_default()
            .to_owned()
    };
    let tokens = |number: u32, lasts: u64| json!({ "access_token": format!("a{number}"), "expires_in": lasts, "refresh_token": format!("r{number}") });
    match path {
        "/oauth2/device_authorization" => {
            assert_eq!(field("client_id"), "innatical-cli");
            (
                200,
                json!({
                    "device_code": "d", "user_code": "ABCD-EFGH", "expires_in": 60, "interval": 1,
                    "verification_uri_complete": "https://account.example.com/device?code=ABCD-EFGH",
                }),
            )
        }
        "/oauth2/token" if field("grant_type") == "refresh_token" => {
            if world.ended || field("refresh_token") != format!("r{}", world.refreshes) {
                return (400, json!({ "error": "invalid_grant" }));
            }
            world.refreshes += 1;
            (200, tokens(world.refreshes, 600))
        }
        "/oauth2/token" => {
            world.polls += 1;
            match world.polls {
                1 => (400, json!({ "error": "authorization_pending" })),
                _ => (200, tokens(0, world.lasts)),
            }
        }
        "/oauth2/revoke" => {
            world.revoked.push(field("token"));
            (200, json!({}))
        }
        "/cloud/me" => (200, json!({ "email": "sam@example.com" })),
        "/cloud/servers" => {
            assert_eq!(authorization, format!("Bearer a{}", world.refreshes));
            (
                200,
                json!([{
                    "id": "s1", "name": "acme", "address": "acme.example.com", "can_visit": true,
                    "last_seen_at": null, "organization": null,
                }]),
            )
        }
        path => panic!("nobody answers {path}"),
    }
}

struct Bed {
    folder: PathBuf,
    url: String,
    world: Arc<Mutex<World>>,
}

impl Bed {
    fn new(name: &str, lasts: u64) -> Self {
        let folder = std::env::temp_dir().join(format!("innatical-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let listener = TcpListener::bind("localhost:0").unwrap();
        let url = format!("http://localhost:{}", listener.local_addr().unwrap().port());
        let world = Arc::new(Mutex::new(World { lasts, ..World::default() }));
        let shared = world.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let world = shared.clone();
                thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut lines = Vec::new();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) <= 2 {
                            break;
                        }
                        lines.push(line.trim_end().to_owned());
                    }
                    let Some(first) = lines.first() else { return };
                    let header = |name: &str| {
                        lines
                            .iter()
                            .filter_map(|line| line.split_once(": "))
                            .find(|(key, _)| key.eq_ignore_ascii_case(name))
                            .map_or("", |(_, value)| value)
                    };
                    let mut body = vec![0; header("content-length").parse().unwrap_or(0)];
                    reader.read_exact(&mut body).unwrap();
                    let path = first.split(' ').nth(1).unwrap();
                    let body = String::from_utf8(body).unwrap();
                    let (status, body) = answer(path, header("authorization"), &body, &mut world.lock().unwrap());
                    let body = body.to_string();
                    let length = body.len();
                    write!(
                        &stream,
                        "HTTP/1.1 {status} OK\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n{body}"
                    )
                    .unwrap();
                });
            }
        });
        Self { folder, url, world }
    }

    fn start(&self, args: &[&str]) -> Child {
        Command::new(env!("CARGO_BIN_EXE_inn"))
            .args(args)
            .env("XDG_CONFIG_HOME", &self.folder)
            .env("APPDATA", &self.folder)
            .env("XDG_DATA_HOME", self.folder.join("data"))
            .env("LOCALAPPDATA", self.folder.join("data"))
            .env("INNATICAL_API_URL", &self.url)
            .env("INNATICAL_KEYCHAIN", "off")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn inn(&self, args: &[&str]) -> Output {
        self.start(args).wait_with_output().unwrap()
    }
}

impl Drop for Bed {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn good(output: Output) -> String {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

fn token(output: Output) -> String {
    let found: Value = serde_json::from_str(&good(output)).unwrap();
    found["token"].as_str().unwrap().to_owned()
}

#[test]
fn signs_in_lists_servers_and_signs_out() {
    let bed = Bed::new("login", 600);
    assert!(!bed.inn(&["token"]).status.success());
    let login = bed.inn(&["login"]);
    assert!(String::from_utf8_lossy(&login.stderr).contains("ABCD-EFGH"));
    assert!(String::from_utf8_lossy(&login.stderr).contains("saved unencrypted"));
    good(login);
    assert_eq!(bed.world.lock().unwrap().polls, 2);
    assert_eq!(good(bed.inn(&["whoami"])).trim(), "sam@example.com");
    assert_eq!(token(bed.inn(&["token"])), "a0");
    let listed: Value = serde_json::from_str(&good(bed.inn(&["cloud", "--json"]))).unwrap();
    assert_eq!(listed[0]["name"], "acme");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let kept = fs::metadata(bed.folder.join("innatical-cli/account.json")).unwrap();
        assert_eq!(kept.permissions().mode() & 0o777, 0o600);
    }
    good(bed.inn(&["logout"]));
    assert_eq!(bed.world.lock().unwrap().revoked, ["r0"]);
    assert!(!bed.inn(&["whoami"]).status.success());
}

#[test]
fn commands_running_together_refresh_once() {
    let bed = Bed::new("refresh", 1);
    good(bed.inn(&["login"]));
    let running: Vec<_> = (0..6).map(|_| bed.start(&["token"])).collect();
    for child in running {
        assert_eq!(token(child.wait_with_output().unwrap()), "a1");
    }
    assert_eq!(bed.world.lock().unwrap().refreshes, 1);
}

#[test]
fn a_sign_in_that_ended_is_forgotten() {
    let bed = Bed::new("ended", 1);
    good(bed.inn(&["login"]));
    bed.world.lock().unwrap().ended = true;
    let refused = bed.inn(&["token"]);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("inn login"));
    assert!(!bed.inn(&["whoami"]).status.success());
}
