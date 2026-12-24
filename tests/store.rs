use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::PathBuf,
};

use innatical_cli::{components::Component, github::GitHub, store::Store};
use sha2::{Digest, Sha256};

const REPO: &str = "acme/tool";
const ASSET: &str = "acme-tool";

struct Bed {
    dir: PathBuf,
    component: Component,
    store: Store,
}

impl Bed {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("inn-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cdn = dir.join("cdn");
        fs::create_dir_all(&cdn).unwrap();
        let builds = vec![(std::env::consts::OS, std::env::consts::ARCH, ASSET)].leak();
        let base = serve(cdn);
        let component = Component {
            id: "tool",
            about: "",
            repo: REPO,
            checksums: "SHA256SUMS",
            builds,
            program: "inn tool",
            args: &[],
        };
        let store = Store::new(dir.join("data"), GitHub::at(&base, &base));
        Self { dir, component, store }
    }

    /// Releases `contents` as `tag`. Releases with a pre-release version only show up in the API's list.
    fn publish(&self, tag: &str, contents: &[u8]) {
        let sum: String = Sha256::digest(contents).iter().map(|byte| format!("{byte:02x}")).collect();
        let folder = format!("{REPO}/releases/download/{}", tag.replace('+', "%2B"));
        self.put(&format!("{folder}/{ASSET}"), contents);
        self.put(&format!("{folder}/SHA256SUMS"), format!("{sum}  {ASSET}\n").as_bytes());
        if !tag.contains('-') {
            self.put(&format!("{REPO}/releases/latest"), tag.as_bytes());
        }
        let list = format!("repos/{REPO}/releases");
        let mut releases: Vec<serde_json::Value> = fs::read(self.dir.join("cdn").join(&list).join("list"))
            .map(|bytes| serde_json::from_slice(&bytes).unwrap())
            .unwrap_or_default();
        releases.push(serde_json::json!({ "tag_name": tag, "draft": false, "assets": [{ "name": ASSET }] }));
        releases.push(serde_json::json!({ "tag_name": "v99.0.0+other", "draft": false, "assets": [] }));
        self.put(&format!("{list}/list"), &serde_json::to_vec(&releases).unwrap());
    }

    fn put(&self, key: &str, contents: &[u8]) {
        let path = self.dir.join("cdn").join(key);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn contents(&self) -> Vec<u8> {
        fs::read(self.store.path(&self.component)).unwrap()
    }
}

impl Drop for Bed {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn serve(root: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut header = String::new();
            while reader.read_line(&mut header).unwrap() > 0 && !header.trim().is_empty() {
                header.clear();
            }
            let path = line.split_whitespace().nth(1).unwrap().trim_start_matches('/');
            let file = match path.split_once('?') {
                Some((list, _)) => format!("{list}/list"),
                None => path.to_owned(),
            };
            let (status, body) = match fs::read(root.join(file)) {
                Ok(tag) if path.ends_with("/releases/latest") => {
                    let tag = String::from_utf8(tag).unwrap().replace('+', "%2B");
                    (format!("302 Found\r\nlocation: /{REPO}/releases/tag/{tag}"), Vec::new())
                }
                Ok(body) => ("200 OK".to_owned(), body),
                Err(_) => ("404 Not Found".to_owned(), Vec::new()),
            };
            let head = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
        }
    });
    format!("http://{address}")
}

#[test]
fn installs_updates_and_removes() {
    let bed = Bed::new("lifecycle");
    bed.publish("v1.0.0", b"one");
    assert_eq!(bed.store.add(&bed.component, "stable").unwrap().version, "1.0.0");
    assert_eq!(bed.contents(), b"one");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(bed.store.path(&bed.component)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }
    assert_eq!(bed.store.update(&bed.component).unwrap(), None);

    bed.publish("v1.1.0+tool.other", b"two");
    assert_eq!(bed.store.update(&bed.component).unwrap().unwrap().version, "1.1.0");
    assert_eq!(bed.contents(), b"two");
    assert_eq!(bed.store.update(&bed.component).unwrap(), None);

    assert!(bed.store.remove(&bed.component).unwrap());
    assert!(!bed.store.path(&bed.component).exists());
    assert_eq!(bed.store.installed(&bed.component).unwrap(), None);
    assert!(!bed.store.remove(&bed.component).unwrap());
    assert!(bed.store.update(&bed.component).is_err());
}

#[test]
fn updates_stay_on_their_channel_and_add_switches_it() {
    let bed = Bed::new("channels");
    let error = bed.store.add(&bed.component, "stable").unwrap_err().to_string();
    assert!(error.contains("--beta"), "{error}");

    bed.publish("v2.0.0-beta.1", b"beta");
    bed.store.add(&bed.component, "beta").unwrap();
    bed.publish("v1.0.0", b"stable");
    bed.publish("v2.0.0-beta.2", b"newer beta");
    assert_eq!(bed.store.update(&bed.component).unwrap().unwrap().version, "2.0.0-beta.2");

    let installed = bed.store.add(&bed.component, "stable").unwrap();
    assert_eq!((installed.version.as_str(), installed.channel.as_str()), ("1.0.0", "stable"));
    assert_eq!(bed.contents(), b"stable");
}

#[test]
fn a_bad_download_leaves_the_installed_one_alone() {
    let bed = Bed::new("tampered");
    bed.publish("v1.0.0", b"good");
    bed.store.add(&bed.component, "stable").unwrap();

    bed.publish("v1.1.0", b"whole");
    let file = format!("{REPO}/releases/download/v1.1.0/{ASSET}");
    bed.put(&file, b"swap'd");
    assert!(bed.store.update(&bed.component).is_err());
    bed.put(&file, b"sig");
    assert!(bed.store.update(&bed.component).is_err());
    bed.put(&format!("{REPO}/releases/download/v1.1.0/SHA256SUMS"), b"");
    assert!(bed.store.update(&bed.component).is_err());

    assert_eq!(bed.contents(), b"good");
    assert_eq!(bed.store.installed(&bed.component).unwrap().unwrap().version, "1.0.0");
    let folder = bed.store.path(&bed.component).parent().unwrap().to_owned();
    assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
}

#[test]
fn replaces_itself() {
    let bed = Bed::new("self");
    bed.publish("v1.1.0", b"new");
    let path = bed.dir.join("inn");
    fs::write(&path, b"old").unwrap();
    assert_eq!(bed.store.update_self(&bed.component, "1.1.0", &path).unwrap(), None);
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(
        bed.store.update_self(&bed.component, "1.0.0", &path).unwrap().as_deref(),
        Some("1.1.0")
    );
    assert_eq!(fs::read(&path).unwrap(), b"new");
}
