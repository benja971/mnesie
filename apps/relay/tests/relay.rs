//! Tests du relais par son interface HTTP, contre le vrai binaire.

#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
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

/// Un jeton de laptop invité, de 43 caractères comme un vrai.
fn guest(name: &str) -> String {
    format!("{name:-<43}")
}

fn temporary_directory() -> PathBuf {
    let directory = std::env::temp_dir().join(format!(
        "mnesie-relay-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&directory).expect("dossier de test");
    directory
}

struct Relay {
    process: Child,
    url: String,
    directory: PathBuf,
    settings: Settings,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

type Settings = Vec<(&'static str, String)>;

fn command(directory: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mnesie-relay"));
    command
        .env("MNESIE_RELAY_LISTEN", "127.0.0.1:0")
        .env("MNESIE_RELAY_DATABASE", directory.join("relay.db"))
        .env("MNESIE_RELAY_LAPTOP_TOKEN_SHA256", sha256(LAPTOP))
        .env("MNESIE_RELAY_PROXIED", "true")
        .env("MNESIE_RELAY_APP", directory.join("app"));
    command
}

fn spawn(directory: &Path, settings: &Settings) -> (Child, String) {
    let mut process = command(directory)
        .envs(settings.iter().map(|(name, value)| (name, value)))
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
        Self::with(&[])
    }

    fn open() -> Self {
        Self::with(&[("MNESIE_RELAY_SIGNUP", "open")])
    }

    fn with(settings: &[(&'static str, &str)]) -> Self {
        let directory = temporary_directory();
        Self::on(directory, settings)
    }

    fn on(directory: PathBuf, settings: &[(&'static str, &str)]) -> Self {
        let settings = settings
            .iter()
            .map(|(name, value)| (*name, (*value).to_string()))
            .collect();
        let (process, url) = spawn(&directory, &settings);
        Self {
            process,
            url,
            directory,
            settings,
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
        (self.process, self.url) = spawn(&self.directory, &self.settings);
    }

    /// Vieillit les données, relais arrêté : il les relit au démarrage.
    fn restart_after(&mut self, sql: &str) {
        self.stop();
        let database = rusqlite::Connection::open(self.directory.join("relay.db")).expect("base");
        database.execute_batch(sql).expect("données vieillies");
        drop(database);
        self.restart();
    }

    fn call(&self, method: &str, path: &str, token: &str, body: &[u8]) -> (u16, Vec<u8>) {
        self.call_from("192.0.2.1", method, path, token, body)
    }

    fn call_from(
        &self,
        origin: &str,
        method: &str,
        path: &str,
        token: &str,
        body: &[u8],
    ) -> (u16, Vec<u8>) {
        let agent: Agent = Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.url))
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .header("X-Forwarded-For", format!("203.0.113.9, {origin}"))
            .body(body)
            .expect("requête");
        let mut response = agent.run(request).expect("réponse du relais");
        let status = response.status().as_u16();
        let body = response.body_mut().read_to_vec().expect("corps");
        (status, body)
    }

    fn pair(&self, device: &str, token: &str) -> u16 {
        self.pair_for(LAPTOP, device, token)
    }

    fn pair_for(&self, laptop: &str, device: &str, token: &str) -> u16 {
        let body = json!({ "token_sha256": sha256(token) }).to_string();
        let path = format!("/v1/devices/{device}");
        self.call("PUT", &path, laptop, body.as_bytes()).0
    }

    /// Inscrit un PC invité, depuis une adresse à lui.
    fn sign_up(&self, name: &str) -> String {
        let token = guest(name);
        let number = COUNTER.fetch_add(1, Ordering::Relaxed);
        let origin = format!("2001:db8:0:{number:x}::1");
        let (status, _) = self.call_from(&origin, "POST", "/v1/accounts", &token, b"{}");
        assert_eq!(status, 201);
        token
    }

    fn error(&self, method: &str, path: &str, token: &str, body: &[u8]) -> (u16, String) {
        let (status, body) = self.call(method, path, token, body);
        let error: Value = serde_json::from_slice(&body).expect("erreur JSON");
        (status, error["error"].as_str().expect("code").to_string())
    }

    fn account(&self, token: &str) -> Value {
        let (status, body) = self.call("GET", "/v1/account", token, b"");
        assert_eq!(status, 200);
        serde_json::from_slice(&body).expect("Compte")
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
    let relay = Relay::with(&[("MNESIE_RELAY_MAILBOX_BYTES", "100")]);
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
    std::fs::write(app.join("index.html"), "<title>Mnésie</title>").expect("page");
    let mut response = ureq::get(format!("{}/", relay.url)).call().expect("page");
    let policy = response.headers()["content-security-policy"].clone();
    assert!(policy.to_str().expect("CSP").contains("default-src 'self'"));
    assert_eq!(response.headers()["x-robots-tag"], "noindex");
    let page = response.body_mut().read_to_string().expect("corps");
    assert_eq!(page, "<title>Mnésie</title>");
    assert_eq!(relay.call("GET", "/../relay.db", PHONE, b"").0, 404);
    assert_eq!(relay.call("GET", "/v1/inconnu", PHONE, b"").0, 404);
    // Le service worker de l'app intercepte ce partage. S'il manque, le relais
    // refuse le lien en clair.
    assert_eq!(relay.call("POST", "/partage", "", b"lien").0, 405);
}

#[test]
fn replacing_a_file_of_the_app_changes_its_version() {
    let relay = Relay::with_phone();
    let app = relay.directory.join("app");
    std::fs::create_dir_all(&app).expect("dossier de l'app");
    let worker = || relay.call("GET", "/sw.js", "", b"");
    assert_eq!(worker().0, 404);
    let source = "const VERSION = 'dev';\nconst FILES = [\n  '/',\n];\n";
    std::fs::write(app.join("sw.js"), source).expect("service worker");
    assert_eq!(worker().0, 500, "un fichier manque");
    std::fs::write(app.join("index.html"), "un").expect("page");
    let first = worker();
    assert_eq!(first.0, 200);
    assert_ne!(first.1, source.as_bytes());
    assert_eq!(first, worker());
    std::fs::write(app.join("index.html"), "deux").expect("page");
    assert_ne!(first, worker());
}

/// `mnesie serve` a le même test : les deux donnent la même empreinte.
#[test]
fn the_real_app_has_the_version_of_its_files() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/interface");
    let read = |path: &str| {
        let name = match path.trim_start_matches('/') {
            "" => "index.html",
            name => name,
        };
        Ok(std::fs::read(app.join(name))?)
    };
    let source = std::fs::read_to_string(app.join("sw.js")).expect("service worker");
    let expected = mnesie_app_version::stamp(&source, read).expect("empreinte");
    let relay = Relay::with(&[("MNESIE_RELAY_APP", app.to_str().expect("chemin UTF-8"))]);
    let mut response = ureq::get(format!("{}/sw.js", relay.url))
        .call()
        .expect("service worker");
    assert_eq!(response.headers()["content-type"], "text/javascript");
    assert_eq!(response.headers()["cache-control"], "no-cache");
    assert_eq!(
        response.body_mut().read_to_string().expect("corps"),
        expected
    );
}

#[test]
fn a_new_pc_signs_up_alone_and_uses_its_own_account() {
    let relay = Relay::open();
    let (status, body) = relay.call("GET", "/v1/relay", "", b"");
    assert_eq!(status, 200);
    let description: Value = serde_json::from_slice(&body).expect("description");
    assert_eq!(description["signup"], "open");

    let ada = relay.sign_up("ada");
    assert_eq!(relay.call("POST", "/v1/accounts", &ada, b"{}").0, 200);
    assert_eq!(relay.pair_for(&ada, "phone", "telephone-ada"), 201);
    let link = envelope("lien");
    assert_eq!(relay.deposit("telephone-ada", "laptop", "a", &link), 201);
    let messages = relay.pending(&ada, "");
    assert_eq!(messages[0]["sender"], "phone");
    let path = format!("/v1/messages/{}", messages[0]["seq"]);
    assert_eq!(relay.call("GET", &path, &ada, b""), (200, link));
}

#[test]
fn accounts_never_see_nor_touch_each_other() {
    let relay = Relay::open();
    let (ada, bob) = (relay.sign_up("ada"), relay.sign_up("bob"));
    // Mêmes noms d'appareil et mêmes identifiants de message, exprès.
    for (laptop, phone) in [(&ada, "telephone-ada"), (&bob, "telephone-bob")] {
        assert_eq!(relay.pair_for(laptop, "phone", phone), 201);
        assert_eq!(
            relay.deposit(laptop, "phone", "fiche", &envelope(phone)),
            201
        );
        assert_eq!(
            relay.deposit(phone, "laptop", "envoi", &envelope(phone)),
            201
        );
    }
    assert_eq!(relay.pair("phone", PHONE), 201);
    assert_eq!(relay.pair("owner-only", "tablette"), 201);

    for (token, content) in [
        ("telephone-ada", "telephone-ada"),
        (&ada, "telephone-ada"),
        ("telephone-bob", "telephone-bob"),
        (&bob, "telephone-bob"),
    ] {
        let messages = relay.pending(token, "");
        assert_eq!(messages.len(), 1);
        let path = format!("/v1/messages/{}", messages[0]["seq"]);
        assert_eq!(
            relay.call("GET", &path, token, b""),
            (200, envelope(content))
        );
    }
    assert_eq!(relay.pending_count(LAPTOP, ""), 0);
    assert_eq!(relay.pending_count(PHONE, ""), 0);

    // Chacun compte ses messages à partir de 1 : le numéro ne dit rien des autres.
    assert_eq!(relay.pending(&bob, "")[0]["seq"], 2);
    // Bob n'a pas d'appareil « owner-only » : il n'existe pas pour lui.
    let link = envelope("lien");
    assert_eq!(relay.deposit(&bob, "owner-only", "x", &link), 404);
    assert_eq!(
        relay.call("DELETE", "/v1/devices/owner-only", &bob, b"").0,
        404
    );
    // Le jeton d'un appareil n'ouvre pas de Compte et ne s'apparie pas ailleurs.
    assert_eq!(relay.pair_for(&bob, "copy", "telephone-ada"), 409);

    assert_eq!(relay.call("DELETE", "/v1/devices/phone", &bob, b"").0, 204);
    assert_eq!(
        relay.call("GET", "/v1/messages", "telephone-bob", b"").0,
        401
    );
    assert_eq!(relay.pending_count("telephone-ada", ""), 1);
    let (_, devices) = relay.call("GET", "/v1/devices", &bob, b"");
    let devices: Value = serde_json::from_slice(&devices).expect("appareils");
    assert_eq!(devices["devices"].as_array().expect("liste").len(), 1);
}

#[test]
fn leaving_erases_everything_from_the_disk() {
    let relay = Relay::open();
    let ada = relay.sign_up("ada");
    let marker = "CONTENU-DE-ADA";
    assert_eq!(relay.pair_for(&ada, "phone", "telephone-ada"), 201);
    // Plus de messages que n'en efface une transaction.
    for number in 0..40 {
        let id = format!("fiche-{number}");
        assert_eq!(relay.deposit(&ada, "phone", &id, &envelope(marker)), 201);
    }
    assert_eq!(
        relay.call("DELETE", "/v1/account", "telephone-ada", b"").0,
        403
    );
    let id = relay.account(&ada)["id"]
        .as_str()
        .expect("compte")
        .to_string();
    assert_eq!(relay.call("DELETE", "/v1/account", &ada, b"").0, 204);
    for token in [ada.as_str(), "telephone-ada"] {
        assert_eq!(relay.call("GET", "/v1/messages", token, b"").0, 401);
    }
    let database = std::fs::read(relay.directory.join("relay.db")).expect("base");
    for trace in [marker, id.as_str()] {
        assert!(
            !database
                .windows(trace.len())
                .any(|part| part == trace.as_bytes())
        );
    }
}

#[test]
fn signup_follows_the_choice_of_the_host() {
    let secret = "un-code-assez-long";
    let given = json!({ "code": secret }).to_string();
    let signup = |relay: &Relay, body: &str| {
        relay.error("POST", "/v1/accounts", &guest("ada"), body.as_bytes())
    };

    let closed = Relay::start();
    assert_eq!(signup(&closed, &given), (403, "signup_closed".into()));

    let by_code = Relay::with(&[
        ("MNESIE_RELAY_SIGNUP", "code"),
        ("MNESIE_RELAY_SIGNUP_CODE", secret),
    ]);
    assert_eq!(signup(&by_code, "{}"), (403, "wrong_code".into()));
    assert_eq!(
        signup(&by_code, r#"{"code":"autre"}"#),
        (403, "wrong_code".into())
    );
    let (status, _) = by_code.call("POST", "/v1/accounts", &guest("ada"), given.as_bytes());
    assert_eq!(status, 201);

    let open = Relay::open();
    assert_eq!(
        open.error("POST", "/v1/accounts", &"a".repeat(42), b"{}"),
        (400, "weak_token".into())
    );
    assert_eq!(
        open.call("POST", "/v1/accounts", &"a".repeat(43), b"{}").0,
        201
    );
}

#[test]
fn a_bad_setting_stops_the_relay_at_startup() {
    for (name, value) in [
        ("MNESIE_RELAY_SIGNUP", "oui"),
        ("MNESIE_RELAY_SIGNUP", "code"),
        ("MNESIE_RELAY_PROXIED", "1"),
        ("MNESIE_RELAY_GUESTS_BYTES", "5G"),
        ("MNESIE_RELAY_LAPTOP_TOKEN_SHA256", "abc"),
    ] {
        let directory = temporary_directory();
        let output = command(&directory)
            .env(name, value)
            .output()
            .expect("relais");
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(name));
        std::fs::remove_dir_all(&directory).expect("nettoyage");
    }
}

#[test]
fn pausing_guests_keeps_the_owner_served_and_their_data() {
    let mut relay = Relay::open();
    assert_eq!(relay.pair("phone", PHONE), 201);
    let ada = relay.sign_up("ada");
    assert_eq!(relay.pair_for(&ada, "phone", "telephone-ada"), 201);
    assert_eq!(relay.deposit(&ada, "phone", "a", &envelope("fiche")), 201);

    relay.settings = vec![("MNESIE_RELAY_SIGNUP", "paused".into())];
    relay.restart();
    let messages = relay.error("GET", "/v1/messages", "telephone-ada", b"");
    assert_eq!(messages, (503, "paused".into()));
    assert_eq!(relay.deposit(PHONE, "laptop", "a", &envelope("lien")), 201);

    relay.settings = vec![("MNESIE_RELAY_SIGNUP", "closed".into())];
    relay.restart();
    assert_eq!(relay.pending_count("telephone-ada", ""), 1);
}

#[test]
fn full_guests_are_refused_without_blocking_the_owner() {
    // Une ligne compte pour 1024 octets, en plus de son enveloppe de 132 octets.
    let relay = Relay::with(&[
        ("MNESIE_RELAY_SIGNUP", "open"),
        ("MNESIE_RELAY_GUEST_MAILBOX_BYTES", "264"),
        ("MNESIE_RELAY_GUEST_ACCOUNT_BYTES", "3468"),
        ("MNESIE_RELAY_GUESTS_BYTES", "4624"),
        ("MNESIE_RELAY_GUEST_DEVICES", "2"),
        ("MNESIE_RELAY_GUEST_ACCOUNTS", "2"),
    ]);
    let message = envelope(&"x".repeat(100));
    let deposit = |token: &str, recipient: &str, id: &str| {
        let path = format!("/v1/devices/{recipient}/messages/{id}");
        let (status, body) = relay.call("PUT", &path, token, &message);
        (status, String::from_utf8(body).expect("réponse"))
    };
    let full = (507, r#"{"error":"mailbox_full"}"#.to_string());
    let relay_full = (507, r#"{"error":"relay_full"}"#.to_string());

    let ada = relay.sign_up("ada");
    assert_eq!(relay.pair_for(&ada, "phone", "telephone-ada"), 201);
    assert_eq!(relay.pair_for(&ada, "tablet", "tablette-ada"), 201);
    assert_eq!(relay.pair_for(&ada, "third", "troisieme"), 403);
    // Boîte pleine, puis Compte plein.
    assert_eq!(deposit(&ada, "phone", "a").0, 201);
    assert_eq!(deposit(&ada, "phone", "b").0, 201);
    assert_eq!(deposit(&ada, "phone", "c"), full);
    assert_eq!(deposit(&ada, "tablet", "a").0, 201);
    assert_eq!(deposit(&ada, "tablet", "b"), full);
    assert_eq!(relay.account(&ada)["stored_bytes"], 3468);

    let bob = relay.sign_up("bob");
    assert_eq!(relay.pair_for(&bob, "phone", "telephone-bob"), 201);
    assert_eq!(deposit(&bob, "phone", "a").0, 201);
    assert_eq!(deposit(&bob, "phone", "b"), relay_full);
    let (status, error) = relay.error("POST", "/v1/accounts", &guest("eve"), b"{}");
    assert_eq!((status, error.as_str()), (507, "relay_full"));

    assert_eq!(relay.pair("phone", PHONE), 201);
    assert_eq!(deposit(LAPTOP, "phone", "a").0, 201);

    // Un accusé rend la place de l'enveloppe, une révocation rend tout.
    let path = format!(
        "/v1/messages/{}",
        relay.pending("telephone-ada", "")[0]["seq"]
    );
    assert_eq!(relay.call("DELETE", &path, "telephone-ada", b"").0, 204);
    assert_eq!(relay.call("DELETE", &path, "telephone-ada", b"").0, 204);
    assert_eq!(relay.account(&ada)["stored_bytes"], 3468 - 132);
    for device in ["phone", "tablet"] {
        let path = format!("/v1/devices/{device}");
        assert_eq!(relay.call("DELETE", &path, &ada, b"").0, 204);
    }
    assert_eq!(relay.account(&ada)["stored_bytes"], 0);
    assert_eq!(deposit(&bob, "phone", "b").0, 201);
}

#[test]
fn one_guest_that_floods_the_relay_slows_only_itself() {
    let relay = Relay::open();
    let (ada, bob) = (relay.sign_up("ada"), relay.sign_up("bob"));
    let flooded = (0..1_000).any(|_| relay.call("GET", "/v1/messages", &ada, b"").0 == 429);
    assert!(flooded);
    assert_eq!(relay.call("GET", "/v1/messages", &bob, b"").0, 200);
    for _ in 0..1_000 {
        assert_eq!(relay.call("GET", "/v1/messages", LAPTOP, b"").0, 200);
    }
}

#[test]
fn signups_and_unknown_tokens_are_limited_by_origin() {
    let relay = Relay::open();
    let signup = |origin: &str, name: &str| {
        relay
            .call_from(origin, "POST", "/v1/accounts", &guest(name), b"{}")
            .0
    };
    for number in 0..5 {
        let origin = format!("2001:db8:1:1::{number}");
        assert_eq!(signup(&origin, &format!("a{number}")), 201);
    }
    assert_eq!(signup("2001:db8:1:1::ffff", "a5"), 429);
    assert_eq!(signup("2001:db8:1:2::1", "a5"), 201);

    let guess = |origin: &str| {
        relay
            .call_from(origin, "GET", "/v1/messages", "faux", b"")
            .0
    };
    assert!((0..200).any(|_| guess("198.51.100.1") == 429));
    assert_eq!(guess("198.51.100.2"), 401);
}

/// Une demande dont le corps s'arrête après son premier caractère.
fn start(relay: &Relay, request: &str, token: &str) -> TcpStream {
    let address = relay.url.strip_prefix("http://").expect("adresse");
    let mut stream = TcpStream::connect(address).expect("connexion");
    let request = format!(
        "{request} HTTP/1.1\r\nHost: relais\r\nAuthorization: Bearer {token}\r\n\
         X-Forwarded-For: 198.51.100.7\r\nContent-Type: application/json\r\n\
         Content-Length: 2\r\n\r\n{{"
    );
    stream.write_all(request.as_bytes()).expect("envoi");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("délai de lecture");
    stream
}

fn start_signup(relay: &Relay) -> TcpStream {
    start(relay, "POST /v1/accounts", &guest("inacheve"))
}

fn status(stream: &mut TcpStream) -> String {
    let mut line = [0; 12];
    stream.read_exact(&mut line).expect("réponse du relais");
    String::from_utf8_lossy(&line).into_owned()
}

#[test]
fn an_unfinished_request_ends_by_itself() {
    let relay = Relay::open();
    let mut pairing = start(&relay, "PUT /v1/devices/phone", LAPTOP);
    assert_eq!(status(&mut start_signup(&relay)), "HTTP/1.1 408");
    assert_eq!(status(&mut pairing), "HTTP/1.1 408");
}

#[test]
fn a_closed_relay_answers_a_signup_without_reading_it() {
    let relay = Relay::start();
    // Le délai dépassé donnerait 408.
    assert_eq!(status(&mut start_signup(&relay)), "HTTP/1.1 403");
}

#[test]
fn unfinished_signups_have_a_bounded_number_of_places() {
    const PLACES: usize = 64;
    let relay = Relay::open();
    let sign_up = |name| relay.call("POST", "/v1/accounts", &guest(name), b"{}").0;
    let mut waiting = (1..PLACES)
        .map(|_| start_signup(&relay))
        .collect::<Vec<_>>();
    thread::sleep(Duration::from_secs(1));
    assert_eq!(sign_up("alice"), 201);
    waiting.push(start_signup(&relay));
    thread::sleep(Duration::from_secs(1));
    assert_eq!(sign_up("bob"), 429);
    // Le propriétaire n'attend pas les inscriptions.
    assert_eq!(relay.pair("phone", PHONE), 201);

    for stream in &mut waiting {
        assert_eq!(status(stream), "HTTP/1.1 408");
    }
    // Cette origine ne reprend pas les places qu'elle vient de rendre.
    assert_eq!(status(&mut start_signup(&relay)), "HTTP/1.1 429");
    assert_eq!(sign_up("bob"), 201);
}

#[test]
fn old_data_of_guests_is_erased_and_the_phone_is_told() {
    let mut relay = Relay::open();
    assert_eq!(relay.pair("phone", PHONE), 201);
    assert_eq!(relay.deposit(LAPTOP, "phone", "a", &envelope("fiche")), 201);
    let ada = relay.sign_up("ada");
    assert_eq!(relay.pair_for(&ada, "phone", "telephone-ada"), 201);
    assert_eq!(relay.deposit(&ada, "phone", "a", &envelope("fiche")), 201);
    assert_eq!(
        relay.deposit("telephone-ada", "laptop", "a", &envelope("lien")),
        201
    );

    relay.restart_after("UPDATE messages SET received_at = received_at - 29 * 86400");
    assert_eq!(relay.pending_count("telephone-ada", ""), 1);
    let (_, inbox) = relay.call("GET", "/v1/messages", "telephone-ada", b"");
    assert!(!String::from_utf8_lossy(&inbox).contains("expired_at"));

    relay.restart_after("UPDATE messages SET received_at = received_at - 2 * 86400");
    let (_, inbox) = relay.call("GET", "/v1/messages", "telephone-ada", b"");
    let inbox: Value = serde_json::from_slice(&inbox).expect("boîte");
    assert_eq!(inbox["messages"], json!([]));
    assert!(inbox["expired_at"].is_u64());
    // Un lien partagé attend le PC aussi longtemps que vit le Compte.
    assert_eq!(relay.pending_count(&ada, ""), 1);
    // Rien ne se périme chez le propriétaire.
    assert_eq!(relay.pending_count(PHONE, ""), 1);
}

#[test]
fn abandoned_accounts_are_erased() {
    let mut relay = Relay::open();
    let (ada, bob) = (relay.sign_up("ada"), relay.sign_up("bob"));
    assert_eq!(relay.pair_for(&ada, "phone", "telephone-ada"), 201);
    let age = |days: u32| format!("UPDATE accounts SET seen_at = unixepoch() - {days} * 86400");

    relay.restart_after(&age(1));
    assert_eq!(relay.call("GET", "/v1/account", &bob, b"").0, 200);
    // Bob n'a jamais relié de téléphone, Ada si.
    relay.restart_after(&age(3));
    assert_eq!(relay.call("GET", "/v1/account", &bob, b"").0, 401);
    // Son passage repousse l'effacement.
    assert_eq!(relay.call("GET", "/v1/messages", &ada, b"").0, 200);
    relay.restart_after("UPDATE accounts SET seen_at = seen_at - 89 * 86400");
    assert_eq!(
        relay.call("GET", "/v1/messages", "telephone-ada", b"").0,
        200
    );
    relay.restart_after(&age(91));
    assert_eq!(
        relay.call("GET", "/v1/messages", "telephone-ada", b"").0,
        401
    );
    assert_eq!(relay.call("GET", "/v1/messages", LAPTOP, b"").0, 200);
}

#[test]
fn the_host_lists_and_erases_accounts_while_the_relay_runs() {
    let relay = Relay::open();
    let ada = relay.sign_up("ada");
    let admin = |arguments: &[&str]| {
        let output = command(&relay.directory)
            .args(arguments)
            .output()
            .expect("commande");
        (
            output.status.success(),
            String::from_utf8(output.stdout).expect("sortie"),
        )
    };
    let id = relay.account(&ada)["id"]
        .as_str()
        .expect("compte")
        .to_string();
    let (_, accounts) = admin(&["accounts"]);
    assert_eq!(accounts.lines().count(), 2);
    assert!(accounts.contains(&id));
    assert!(!admin(&["erase", "owner"]).0);
    assert!(!admin(&["erase", "inconnu"]).0);
    assert!(admin(&["erase", &id]).0);
    assert_eq!(relay.call("GET", "/v1/account", &ada, b"").0, 401);
    assert_eq!(relay.call("GET", "/v1/account", LAPTOP, b"").0, 200);
}

/// La base de la première version, qui ne servait qu'un laptop.
const SINGLE_ACCOUNT: &str = include_str!("single-account.sql");

#[test]
fn a_database_of_the_first_version_keeps_its_devices_and_messages() {
    let directory = temporary_directory();
    let database = rusqlite::Connection::open(directory.join("relay.db")).expect("base");
    database
        .execute_batch(SINGLE_ACCOUNT)
        .expect("ancienne base");
    for (device, token) in [("laptop", LAPTOP), ("phone", PHONE)] {
        database
            .execute(
                "INSERT INTO devices VALUES (?1, ?2, 1798434000)",
                rusqlite::params![device, Sha256::digest(token).to_vec()],
            )
            .expect("appareil");
    }
    let link = envelope("lien");
    for (sql, content) in [
        (
            "INSERT INTO messages VALUES (41, 'laptop', 'phone', 'a', ?1, ?2, 36, 1798434000, NULL)",
            Some(&link),
        ),
        (
            "INSERT INTO messages VALUES (42, 'phone', 'laptop', 'b', ?1, ?2, 36, 1798434000, unixepoch())",
            None,
        ),
    ] {
        database
            .execute(
                sql,
                rusqlite::params![Sha256::digest(&link).to_vec(), content],
            )
            .expect("message");
    }
    drop(database);

    let mut relay = Relay::on(directory, &[]);
    for _ in 0..2 {
        let messages = relay.pending(LAPTOP, "");
        assert_eq!(messages[0]["seq"], 41);
        assert_eq!(
            relay.call("GET", "/v1/messages/41", LAPTOP, b""),
            (200, link.clone())
        );
        // Un renvoi de l'ancien message reste reconnu.
        assert_eq!(relay.deposit(LAPTOP, "phone", "b", &link), 200);
        assert_eq!(relay.account(LAPTOP)["stored_bytes"], 2 * 1024 + 36);
        relay.restart();
    }
    // Un téléphone resté ouvert attend les numéros après 42.
    assert_eq!(relay.deposit(LAPTOP, "phone", "c", &link), 201);
    assert_eq!(relay.pending(PHONE, "?after=42")[0]["seq"], 43);
}
