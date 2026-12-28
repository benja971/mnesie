//! Tests du relais par son interface HTTP, contre le vrai binaire.

#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use ureq::Agent;

const LAPTOP: &str = "jeton-du-laptop";
const PHONE: &str = "jeton-du-telephone";

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn sha256(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}

fn envelope(content: &str) -> Vec<u8> {
    let mut bytes = b"SCR1".to_vec();
    bytes.extend([0; 28]);
    bytes.extend(content.as_bytes());
    bytes
}

struct Relay {
    process: Child,
    url: String,
    directory: PathBuf,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn spawn(directory: &Path, mailbox_bytes: u64) -> (Child, String) {
    let mut process = Command::new(env!("CARGO_BIN_EXE_scriptor-relay"))
        .env("SCRIPTOR_RELAY_LISTEN", "127.0.0.1:0")
        .env("SCRIPTOR_RELAY_DATABASE", directory.join("relay.db"))
        .env("SCRIPTOR_RELAY_LAPTOP_TOKEN_SHA256", sha256(LAPTOP))
        .env("SCRIPTOR_RELAY_MAILBOX_BYTES", mailbox_bytes.to_string())
        .env("SCRIPTOR_RELAY_APP", directory.join("app"))
        .stdout(Stdio::piped())
        .spawn()
        .expect("démarrage du relais");
    let mut line = String::new();
    BufReader::new(process.stdout.take().expect("sortie du relais"))
        .read_line(&mut line)
        .expect("adresse du relais");
    let address = line
        .trim()
        .strip_prefix("écoute sur ")
        .expect("annonce de l'adresse");
    let url = format!("http://{address}");
    (process, url)
}

impl Relay {
    fn start() -> Self {
        Self::with_mailbox_bytes(1024 * 1024)
    }

    fn with_mailbox_bytes(mailbox_bytes: u64) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "scriptor-relay-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&directory).expect("dossier de test");
        let (process, url) = spawn(&directory, mailbox_bytes);
        Self {
            process,
            url,
            directory,
        }
    }

    fn with_phone() -> Self {
        let relay = Self::start();
        assert_eq!(relay.pair("phone", PHONE), 201);
        relay
    }

    fn stop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }

    fn restart(&mut self) {
        self.stop();
        (self.process, self.url) = spawn(&self.directory, 1024 * 1024);
    }

    fn call(&self, method: &str, path: &str, token: &str, body: &[u8]) -> (u16, Vec<u8>) {
        let agent: Agent = Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.url))
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(body)
            .expect("requête");
        let mut response = agent.run(request).expect("réponse du relais");
        let status = response.status().as_u16();
        let body = response.body_mut().read_to_vec().expect("corps");
        (status, body)
    }

    fn pair(&self, device: &str, token: &str) -> u16 {
        let body = json!({ "token_sha256": sha256(token) }).to_string();
        self.call(
            "PUT",
            &format!("/v1/devices/{device}"),
            LAPTOP,
            body.as_bytes(),
        )
        .0
    }

    fn deposit(&self, token: &str, recipient: &str, id: &str, envelope: &[u8]) -> u16 {
        let path = format!("/v1/devices/{recipient}/messages/{id}");
        self.call("PUT", &path, token, envelope).0
    }

    fn pending(&self, token: &str, query: &str) -> Vec<Value> {
        let (status, body) = self.call("GET", &format!("/v1/messages{query}"), token, b"");
        assert_eq!(status, 200);
        let page: Value = serde_json::from_slice(&body).expect("liste JSON");
        page["messages"].as_array().expect("messages").clone()
    }

    fn pending_count(&self, token: &str, query: &str) -> usize {
        self.pending(token, query).len()
    }
}

#[test]
fn a_link_waits_for_the_laptop_and_disappears_once_acknowledged() {
    let relay = Relay::with_phone();
    let link = envelope("lien");
    assert_eq!(relay.deposit(PHONE, "laptop", "envoi-1", &link), 201);

    let messages = relay.pending(LAPTOP, "");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["message_id"], "envoi-1");
    assert_eq!(messages[0]["sender"], "phone");
    let path = format!("/v1/messages/{}", messages[0]["seq"]);
    assert_eq!(relay.call("GET", &path, LAPTOP, b""), (200, link));

    assert_eq!(relay.call("DELETE", &path, LAPTOP, b"").0, 204);
    assert_eq!(relay.call("DELETE", &path, LAPTOP, b"").0, 204);
    assert_eq!(relay.call("GET", &path, LAPTOP, b"").0, 404);
    assert_eq!(relay.pending_count(LAPTOP, ""), 0);
}

#[test]
fn a_waiting_link_survives_a_restart() {
    let mut relay = Relay::with_phone();
    let link = envelope("lien");
    assert_eq!(relay.deposit(PHONE, "laptop", "envoi-1", &link), 201);
    relay.restart();
    let messages = relay.pending(LAPTOP, "");
    let path = format!("/v1/messages/{}", messages[0]["seq"]);
    assert_eq!(relay.call("GET", &path, LAPTOP, b""), (200, link));
}

#[test]
fn a_retry_is_never_delivered_twice() {
    let relay = Relay::with_phone();
    let link = envelope("lien");
    assert_eq!(relay.deposit(PHONE, "laptop", "envoi-1", &link), 201);
    assert_eq!(relay.deposit(PHONE, "laptop", "envoi-1", &link), 200);
    let messages = relay.pending(LAPTOP, "");
    assert_eq!(messages.len(), 1);

    let path = format!("/v1/messages/{}", messages[0]["seq"]);
    assert_eq!(relay.call("DELETE", &path, LAPTOP, b"").0, 204);
    assert_eq!(relay.deposit(PHONE, "laptop", "envoi-1", &link), 200);
    assert_eq!(relay.pending_count(LAPTOP, ""), 0);

    let other = envelope("autre lien");
    assert_eq!(relay.deposit(PHONE, "laptop", "envoi-1", &other), 409);
}

#[test]
fn a_deposit_wakes_the_waiting_device() {
    let relay = Relay::with_phone();
    thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            let started = Instant::now();
            (relay.pending(PHONE, "?wait=20"), started.elapsed())
        });
        thread::sleep(Duration::from_millis(300));
        assert_eq!(
            relay.deposit(LAPTOP, "phone", "fiche-1", &envelope("fiche")),
            201
        );
        let (messages, elapsed) = waiting.join().expect("attente");
        assert_eq!(messages.len(), 1);
        assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    });

    let started = Instant::now();
    let last = relay.pending(PHONE, "")[0]["seq"].clone();
    assert_eq!(
        relay.pending_count(PHONE, &format!("?after={last}&wait=1")),
        0
    );
    assert!(started.elapsed() >= Duration::from_secs(1));
}

#[test]
fn each_device_reads_only_its_own_mailbox() {
    let relay = Relay::with_phone();
    assert_eq!(relay.pair("tablet", "jeton-tablette"), 201);
    assert_eq!(
        relay.deposit(LAPTOP, "phone", "fiche-1", &envelope("fiche")),
        201
    );
    let path = format!("/v1/messages/{}", relay.pending(PHONE, "")[0]["seq"]);
    assert_eq!(relay.pending_count("jeton-tablette", ""), 0);
    for method in ["GET", "DELETE"] {
        assert_eq!(relay.call(method, &path, "jeton-tablette", b"").0, 404);
    }
    assert_eq!(relay.pending(PHONE, "").len(), 1);
    assert_eq!(
        relay.deposit(PHONE, "tablet", "envoi-1", &envelope("lien")),
        403
    );
}

#[test]
fn only_the_laptop_manages_devices() {
    let relay = Relay::with_phone();
    let body = json!({ "token_sha256": sha256("autre") }).to_string();
    for (method, path) in [
        ("GET", "/v1/devices"),
        ("PUT", "/v1/devices/other"),
        ("DELETE", "/v1/devices/phone"),
    ] {
        assert_eq!(relay.call(method, path, PHONE, body.as_bytes()).0, 403);
        assert_eq!(relay.call(method, path, "inconnu", body.as_bytes()).0, 401);
    }
    assert_eq!(relay.call("GET", "/v1/messages", "", b"").0, 401);
    assert_eq!(
        relay.call("DELETE", "/v1/devices/laptop", LAPTOP, b"").0,
        403
    );
}

#[test]
fn a_revoked_device_loses_access_and_its_mailbox() {
    let relay = Relay::with_phone();
    assert_eq!(relay.pair("phone", PHONE), 200);
    assert_eq!(relay.pair("phone", "nouveau"), 409);
    assert_eq!(relay.pair("double", PHONE), 409);
    assert_eq!(
        relay.deposit(LAPTOP, "phone", "fiche-1", &envelope("fiche")),
        201
    );
    assert_eq!(
        relay.call("DELETE", "/v1/devices/phone", LAPTOP, b"").0,
        204
    );
    assert_eq!(relay.call("GET", "/v1/messages", PHONE, b"").0, 401);
    assert_eq!(
        relay.deposit(LAPTOP, "phone", "fiche-2", &envelope("fiche")),
        404
    );
    assert_eq!(relay.pair("phone", "nouveau"), 201);
    assert_eq!(relay.pending_count("nouveau", ""), 0);
}

#[test]
fn plain_text_and_oversized_messages_are_refused() {
    let relay = Relay::with_phone();
    let link = b"https://www.instagram.com/reel/EXAMPLE/?igsh=0123456789";
    assert_eq!(relay.deposit(PHONE, "laptop", "envoi-1", link), 400);
    let oversized = envelope(&"x".repeat(2 * 1024 * 1024));
    assert_eq!(relay.deposit(PHONE, "laptop", "envoi-1", &oversized), 413);
    assert_eq!(
        relay.deposit(PHONE, "laptop", "envoi_1", &envelope("lien")),
        400
    );
}

#[test]
fn a_full_mailbox_accepts_messages_again_once_emptied() {
    let relay = Relay::with_mailbox_bytes(100);
    let message = envelope(&"x".repeat(40));
    assert_eq!(relay.deposit(LAPTOP, "laptop", "a", &message), 201);
    assert_eq!(relay.deposit(LAPTOP, "laptop", "b", &message), 507);
    let path = format!("/v1/messages/{}", relay.pending(LAPTOP, "")[0]["seq"]);
    assert_eq!(relay.call("DELETE", &path, LAPTOP, b"").0, 204);
    assert_eq!(relay.deposit(LAPTOP, "laptop", "b", &message), 201);
}

#[test]
fn acknowledged_content_leaves_the_disk() {
    let relay = Relay::with_phone();
    let marker = "CONTENU-A-EFFACER";
    let on_disk = || {
        let bytes = std::fs::read(relay.directory.join("relay.db")).expect("base");
        bytes
            .windows(marker.len())
            .any(|window| window == marker.as_bytes())
    };
    assert_eq!(
        relay.deposit(PHONE, "laptop", "envoi-1", &envelope(marker)),
        201
    );
    assert!(on_disk());
    let path = format!("/v1/messages/{}", relay.pending(LAPTOP, "")[0]["seq"]);
    assert_eq!(relay.call("DELETE", &path, LAPTOP, b"").0, 204);
    assert!(!on_disk());
}

#[test]
fn the_app_is_served_without_a_token_from_the_same_origin() {
    let relay = Relay::with_phone();
    let app = relay.directory.join("app");
    std::fs::create_dir_all(&app).expect("dossier de l'app");
    std::fs::write(app.join("index.html"), "<title>Scriptor</title>").expect("page");
    let mut response = ureq::get(format!("{}/", relay.url)).call().expect("page");
    let policy = response.headers()["content-security-policy"].clone();
    assert!(policy.to_str().expect("CSP").contains("default-src 'self'"));
    let page = response.body_mut().read_to_string().expect("corps");
    assert_eq!(page, "<title>Scriptor</title>");
    assert_eq!(relay.call("GET", "/../relay.db", PHONE, b"").0, 404);
    assert_eq!(relay.call("GET", "/v1/inconnu", PHONE, b"").0, 404);
    // Le service worker de l'app intercepte ce partage. S'il manque, le relais
    // refuse le lien en clair.
    assert_eq!(relay.call("POST", "/partage", "", b"lien").0, 405);
}
