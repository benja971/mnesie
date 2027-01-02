//! Client du Relais côté laptop : Enveloppes chiffrées, Appareils appairés et
//! routes HTTP. Le protocole est décrit dans `apps/relay/README.md`.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::config::{Config, RelayConfig};
use crate::unique_id::unique_id;

pub const LAPTOP: &str = "laptop";
const MAGIC: &[u8] = b"SCR1";
const NONCE_BYTES: usize = 12;
const MAX_NAME_CHARS: usize = 64;
/// Entre deux regards sur ce qui peut couper une attente.
const INTERRUPTION_CHECK: Duration = Duration::from_secs(1);

/// Clé partagée avec un seul téléphone. Jamais envoyée au Relais.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Key([u8; 32]);

impl TryFrom<String> for Key {
    type Error = anyhow::Error;

    fn try_from(text: String) -> Result<Self> {
        let bytes = URL_SAFE_NO_PAD.decode(text).context("decoding phone key")?;
        bytes
            .try_into()
            .map(Self)
            .map_err(|_| anyhow!("a phone key must contain 32 bytes"))
    }
}

impl From<Key> for String {
    fn from(key: Key) -> Self {
        URL_SAFE_NO_PAD.encode(key.0)
    }
}

/// Expéditeur, destinataire et identifiant : authentifiés avec le contenu.
#[derive(Clone, Copy)]
pub struct Address<'a> {
    pub sender: &'a str,
    pub recipient: &'a str,
    pub message_id: &'a str,
}

impl Address<'_> {
    fn associated_data(self) -> String {
        format!("{}\n{}\n{}", self.sender, self.recipient, self.message_id)
    }
}

impl Key {
    fn generate() -> Result<Self> {
        random_bytes().map(Self)
    }

    pub fn seal(&self, address: Address<'_>, message: &Value) -> Result<Vec<u8>> {
        self.seal_with(address, message, random_bytes()?)
    }

    fn seal_with(
        &self,
        address: Address<'_>,
        message: &Value,
        nonce: [u8; NONCE_BYTES],
    ) -> Result<Vec<u8>> {
        let clear = serde_json::to_vec(message).context("serializing relay message")?;
        let sealed = Aes256Gcm::new(&self.0.into())
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &clear,
                    aad: address.associated_data().as_bytes(),
                },
            )
            .map_err(|_| anyhow!("encrypting relay message"))?;
        Ok([MAGIC, &nonce, &sealed].concat())
    }

    pub fn open(&self, address: Address<'_>, envelope: &[u8]) -> Result<Vec<u8>> {
        let (nonce, sealed) = envelope
            .strip_prefix(MAGIC)
            .and_then(<[u8]>::split_first_chunk::<NONCE_BYTES>)
            .context("relay message is not a known envelope")?;
        Aes256Gcm::new(&self.0.into())
            .decrypt(
                &Nonce::from(*nonce),
                Payload {
                    msg: sealed,
                    aad: address.associated_data().as_bytes(),
                },
            )
            .map_err(|_| anyhow!("relay envelope does not match this phone's key"))
    }
}

fn random_bytes<const LENGTH: usize>() -> Result<[u8; LENGTH]> {
    let mut bytes = [0; LENGTH];
    getrandom::fill(&mut bytes).map_err(|error| anyhow!("reading random bytes: {error}"))?;
    Ok(bytes)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Phone {
    /// Identifiant de l'appairage, le seul nom que voit le Relais.
    pub name: String,
    pub key: Key,
    /// Nom donné par la personne.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<u64>,
}

/// Dossier privé des clés et de l'état de synchronisation.
pub fn directory() -> Result<PathBuf> {
    let directory = dirs::data_dir()
        .context("resolving data directory")?
        .join("mnesie")
        .join("relay");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&directory)
        .with_context(|| format!("creating {}", directory.display()))?;
    Ok(directory)
}

/// Remplace un fichier que seul son propriétaire peut lire.
pub fn write_private(path: &Path, value: &impl Serialize) -> Result<()> {
    let temporary = path.with_extension(format!("{}.tmp", unique_id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temporary)
        .with_context(|| format!("creating {}", temporary.display()))?;
    file.write_all(&serde_json::to_vec(value).context("serializing relay state")?)
        .and_then(|()| file.sync_all())
        .with_context(|| format!("writing {}", temporary.display()))?;
    fs::rename(&temporary, path).with_context(|| format!("publishing {}", path.display()))
}

pub fn read_private<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T> {
    match fs::read(path) {
        Ok(content) => {
            serde_json::from_slice(&content).with_context(|| format!("parsing {}", path.display()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

fn phones_path() -> Result<PathBuf> {
    Ok(directory()?.join("phones.json"))
}

pub fn phones() -> Result<Vec<Phone>> {
    read_private(&phones_path()?)
}

/// Garde le nom que la personne donne à un appareil.
pub fn rename(name: &str, label: String) -> Result<()> {
    let mut phones = phones()?;
    let phone = phones
        .iter_mut()
        .find(|phone| phone.name == name)
        .context("cet appareil n'est plus relié")?;
    phone.label = Some(label);
    write_private(&phones_path()?, &phones)
}

/// Faux dès que l'appareil est retiré, même s'il est relié de nouveau sous le même nom.
pub fn is_paired(phone: &Phone) -> Result<bool> {
    Ok(phones()?
        .iter()
        .any(|paired| paired.name == phone.name && paired.key == phone.key))
}

/// Date du dernier appairage ou retrait. `None` si aucun appareil n'a été relié.
pub fn phones_modified() -> Result<Option<SystemTime>> {
    let path = phones_path()?;
    match fs::metadata(&path).and_then(|metadata| metadata.modified()) {
        Ok(modified) => Ok(Some(modified)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("checking {}", path.display())),
    }
}

/// État de synchronisation d'un téléphone.
pub fn phone_state_path(name: &str) -> Result<PathBuf> {
    Ok(directory()?.join(format!("phone-{name}.json")))
}

/// Ce qu'un téléphone a dit de lui, et sa dernière visite.
pub fn presence_path(name: &str) -> Result<PathBuf> {
    Ok(directory()?.join(format!("presence-{name}.json")))
}

#[derive(Deserialize)]
pub struct Pending {
    pub seq: u64,
    pub received_at: u64,
    pub message_id: String,
    pub sender: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Delivery {
    Delivered,
    MailboxFull,
    /// Le Relais ne connaît plus cet appareil.
    Gone,
}

pub struct Client {
    url: String,
    token: String,
}

/// Inscription de ce PC, écrite par `mnesie relay join`.
#[derive(Serialize, Deserialize)]
struct Registration {
    url: String,
    token: String,
}

fn registration_path() -> Result<PathBuf> {
    Ok(directory()?.join("account.json"))
}

/// Ce qu'un Relais dit de lui avant une inscription.
#[derive(Deserialize)]
pub struct Description {
    pub signup: Signup,
    /// Page de l'hébergeur : qui il est, ce qu'il garde.
    #[serde(default)]
    pub information: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signup {
    Closed,
    Code,
    Open,
}

/// Ce que le Relais garde pour ce PC.
#[derive(Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub created_at: u64,
    pub devices: u64,
    pub stored_bytes: u64,
}

/// L'adresse d'un Relais. `https://` peut manquer.
pub fn parse_url(text: &str) -> Result<String> {
    let text = if text.contains("://") {
        text.to_string()
    } else {
        format!("https://{text}")
    };
    let url = Url::parse(&text).with_context(|| format!("« {text} » n'est pas une adresse"))?;
    let origin = url.origin().ascii_serialization();
    if url.as_str().trim_end_matches('/') != origin {
        bail!("l'adresse d'un relais s'arrête au nom de domaine : {origin}");
    }
    require_https(&origin)?;
    Ok(origin)
}

fn require_https(url: &str) -> Result<()> {
    if url.starts_with("https://") || url.starts_with("http://127.0.0.1:") {
        Ok(())
    } else {
        bail!("l'adresse du relais doit commencer par https://")
    }
}

fn read_registration() -> Result<Option<Registration>> {
    read_private(&registration_path()?)
}

fn configured_relay() -> Result<Option<RelayConfig>> {
    Ok(Config::load()?.relay)
}

/// L'adresse du Relais que ce PC utilise déjà.
pub fn current_url() -> Result<Option<String>> {
    Ok(match configured_relay()? {
        Some(relay) => Some(relay.url),
        None => read_registration()?.map(|registration| registration.url),
    })
}

impl Client {
    /// Le Relais de la configuration, sinon celui de l'inscription.
    pub fn connect() -> Result<Self> {
        let Some(RelayConfig { url, token_file }) = configured_relay()? else {
            let Registration { url, token } = read_registration()?
                .context("ce PC n'a pas encore de relais : lance `mnesie relay join`")?;
            return Ok(Self { url, token });
        };
        let url = url.trim_end_matches('/').to_string();
        require_https(&url)?;
        let token = fs::read_to_string(&token_file)
            .with_context(|| format!("reading relay token {}", token_file.display()))?
            .trim()
            .to_string();
        if URL_SAFE_NO_PAD
            .decode(&token)
            .map_or(true, |bytes| bytes.len() < 32)
        {
            bail!("the relay token must be at least 32 random bytes in base64url");
        }
        Ok(Self { url, token })
    }

    /// Un PC qui n'est pas encore inscrit, avec un jeton neuf.
    pub fn stranger(url: String) -> Result<Self> {
        let token = URL_SAFE_NO_PAD.encode(random_bytes::<32>()?);
        Ok(Self { url, token })
    }

    pub fn describe(&self) -> Result<Description> {
        match self.call("GET", "/v1/relay", None)? {
            (200, body) => serde_json::from_slice(&body)
                .with_context(|| format!("{} n'est pas un relais Mnésie", self.url)),
            (404, _) => bail!("{} n'est pas un relais Mnésie à jour", self.url),
            (status, _) => bail!("{} a répondu {status}", self.url),
        }
    }

    /// Inscrit ce PC et garde son jeton.
    pub fn sign_up(self, code: Option<&str>) -> Result<()> {
        let body = json!({"code": code}).to_string();
        let body = Some(("application/json", body.as_bytes()));
        let (status, answer) = self.call("POST", "/v1/accounts", body)?;
        let answer = serde_json::from_slice::<Value>(&answer).unwrap_or_default();
        let error = answer.get("error").and_then(Value::as_str);
        match (status, error.unwrap_or_default()) {
            (200 | 201, _) => {}
            (_, "signup_closed") => bail!("ce relais n'accepte pas de nouveau PC"),
            (_, "wrong_code") => bail!("ce code d'inscription n'est pas le bon"),
            (_, "relay_full") => bail!("ce relais est complet : essaie plus tard, ou un autre"),
            (429, _) => bail!("trop d'inscriptions depuis ton réseau : réessaie demain"),
            (status, _) => bail!("l'inscription a échoué : le relais a répondu {status}"),
        }
        let Self { url, token } = self;
        write_private(&registration_path()?, &Some(Registration { url, token }))
    }

    /// Ce que le Relais garde, ou `None` s'il ne connaît plus ce PC.
    pub fn account(&self) -> Result<Option<Account>> {
        match self.call("GET", "/v1/account", None)? {
            (200, body) => serde_json::from_slice(&body)
                .context("réponse du relais illisible")
                .map(Some),
            (401, _) => Ok(None),
            (status, _) => bail!("le relais a répondu {status}"),
        }
    }

    /// Fait tout effacer par le Relais, puis oublie ici les appareils reliés.
    pub fn leave() -> Result<String> {
        if configured_relay()?.is_some() {
            bail!("ce relais vient de config.toml : retire la section [relay] pour en changer");
        }
        let client = Self::connect()?;
        match client.call("DELETE", "/v1/account", None)?.0 {
            // 401 : le Relais avait déjà effacé ce PC.
            204 | 401 => {}
            status => bail!("le relais n'a rien effacé : il a répondu {status}"),
        }
        for phone in phones()? {
            forget_phone_state(&phone.name)?;
        }
        write_private(&phones_path()?, &Vec::<Phone>::new())?;
        write_private(&registration_path()?, &None::<Registration>)?;
        Ok(client.url)
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Result<(u16, Vec<u8>)> {
        let (child, _body_file) = self.launch(method, path, body, Duration::ZERO)?;
        let output = child.wait_with_output().context("waiting for curl")?;
        Ok((relay_status(&output)?, output.stdout))
    }

    /// Lance `curl`. Le jeton passe par stdin : il n'apparaît pas dans les
    /// arguments du processus. Le fichier rendu doit vivre autant que `curl`.
    fn launch(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &[u8])>,
        wait: Duration,
    ) -> Result<(Child, Option<TemporaryFile>)> {
        let max_time = wait.saturating_add(Duration::from_mins(1)).as_secs();
        let mut command = Command::new("curl");
        command
            .args(["-q", "--silent", "--show-error", "--proto", "=https,http"])
            .args(["--connect-timeout", "15", "--request", method])
            .args(["--max-time", &max_time.to_string()])
            .args(["--write-out", "%{stderr}%{http_code}", "--config", "-"]);
        let body_file = body
            .map(|(mime, content)| -> Result<_> {
                let file = TemporaryFile::create(content)?;
                command
                    .args(["--header", &format!("Content-Type: {mime}")])
                    .args(["--header", "Expect:", "--data-binary"])
                    .arg(format!("@{}", file.0.display()));
                Ok(file)
            })
            .transpose()?;
        let mut child = command
            .arg(format!("{}{path}", self.url))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("launching curl")?;
        child
            .stdin
            .take()
            .context("opening curl configuration input")?
            .write_all(format!("header = \"Authorization: Bearer {}\"\n", self.token).as_bytes())
            .context("sending curl configuration")?;
        Ok((child, body_file))
    }

    /// Les messages en attente. S'il n'y en a pas, attend jusqu'à `wait`, ou
    /// jusqu'à ce que `is_interrupted` le demande.
    pub fn pending(
        &self,
        after: u64,
        wait: Duration,
        is_interrupted: impl Fn() -> Result<bool>,
    ) -> Result<Vec<Pending>> {
        #[derive(Deserialize)]
        struct Page {
            messages: Vec<Pending>,
        }
        let path = format!("/v1/messages?after={after}&wait={}", wait.as_secs());
        let (mut child, _) = self.launch("GET", &path, None, wait)?;
        let mut stdout = child.stdout.take().context("opening curl output")?;
        let (sender, answer) = mpsc::channel();
        thread::spawn(move || {
            let mut body = Vec::new();
            // Personne n'écoute plus après une interruption.
            let _ = sender.send(stdout.read_to_end(&mut body).map(|_| body));
        });
        let body = loop {
            match answer.recv_timeout(INTERRUPTION_CHECK) {
                Ok(body) => break body.context("reading curl output")?,
                Err(RecvTimeoutError::Timeout) if is_interrupted()? => {
                    child.kill().context("stopping curl")?;
                    child.wait().context("waiting for curl")?;
                    return Ok(Vec::new());
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => bail!("curl output was lost"),
            }
        };
        let output = child.wait_with_output().context("waiting for curl")?;
        match (relay_status(&output)?, body) {
            (200, body) => Ok(serde_json::from_slice::<Page>(&body)
                .context("parsing relay messages")?
                .messages),
            (401, _) => bail!(
                "{} ne connaît plus ce PC : lance `mnesie relay leave`, puis `mnesie relay join`, et relie tes appareils",
                self.url
            ),
            (status, _) => bail!("listing relay messages returned {status}"),
        }
    }

    pub fn read(&self, seq: u64) -> Result<Vec<u8>> {
        let path = format!("/v1/messages/{seq}");
        match self.call("GET", &path, None)? {
            (200, envelope) => Ok(envelope),
            (status, _) => bail!("reading a relay message returned {status}"),
        }
    }

    pub fn acknowledge(&self, seq: u64) -> Result<()> {
        let path = format!("/v1/messages/{seq}");
        match self.call("DELETE", &path, None)?.0 {
            204 | 404 => Ok(()),
            status => bail!("acknowledging a relay message returned {status}"),
        }
    }

    pub fn deliver(&self, phone: &Phone, message: &Value) -> Result<Delivery> {
        let message_id = unique_id();
        let address = Address {
            sender: LAPTOP,
            recipient: &phone.name,
            message_id: &message_id,
        };
        let envelope = phone.key.seal(address, message)?;
        let path = format!("/v1/devices/{}/messages/{message_id}", phone.name);
        let body = Some(("application/octet-stream", envelope.as_slice()));
        match self.call("PUT", &path, body)?.0 {
            200 | 201 => Ok(Delivery::Delivered),
            507 => Ok(Delivery::MailboxFull),
            404 => Ok(Delivery::Gone),
            // Un message trop gros le restera : il ne doit pas bloquer les suivants.
            413 => {
                eprintln!("message trop gros pour {}, ignoré", phone.name);
                Ok(Delivery::Delivered)
            }
            status => bail!("sending to phone {} returned {status}", phone.name),
        }
    }

    /// Appaire un téléphone et rend le lien secret à lui montrer.
    pub fn pair(&self, name: &str) -> Result<String> {
        if name == LAPTOP
            || !(1..=MAX_NAME_CHARS).contains(&name.len())
            || !name
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-')
        {
            bail!("a device name contains 1 to {MAX_NAME_CHARS} ASCII letters, digits or hyphens");
        }
        let mut phones = phones()?;
        if phones.iter().any(|phone| phone.name == name) {
            bail!("device {name} is already paired: revoke it first");
        }
        let token = URL_SAFE_NO_PAD.encode(random_bytes::<32>()?);
        let key = Key::generate()?;
        let body = json!({"token_sha256": format!("{:x}", Sha256::digest(&token))}).to_string();
        let path = format!("/v1/devices/{name}");
        let body = Some(("application/json", body.as_bytes()));
        match self.call("PUT", &path, body)?.0 {
            201 => {}
            403 => bail!(
                "ce relais n'accepte pas plus d'appareils : retires-en un avec `mnesie device revoke`"
            ),
            409 => bail!("the relay already knows a device named {name}: revoke it first"),
            status => bail!("pairing returned {status}"),
        }
        forget_phone_state(name)?;
        let link = format!(
            "{}/#pair=v1.{name}.{token}.{}",
            self.url,
            String::from(key.clone())
        );
        phones.push(Phone {
            name: name.to_string(),
            key,
            label: None,
            added_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|age| age.as_secs()),
        });
        write_private(&phones_path()?, &phones)?;
        Ok(link)
    }

    /// Retire un téléphone du Relais, puis sa clé de ce PC.
    pub fn revoke(&self, name: &str) -> Result<()> {
        let path = format!("/v1/devices/{name}");
        let known_by_relay = match self.call("DELETE", &path, None)?.0 {
            204 => true,
            404 => false,
            status => bail!("revoking returned {status}"),
        };
        let mut phones = phones()?;
        let paired = phones.len();
        phones.retain(|phone| phone.name != name);
        if !known_by_relay && phones.len() == paired {
            bail!("no device named {name}");
        }
        write_private(&phones_path()?, &phones)?;
        forget_phone_state(name)
    }
}

fn relay_status(output: &Output) -> Result<u16> {
    let report = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        bail!("the relay could not be reached: {}", report.trim());
    }
    report.trim().parse().context("reading the relay status")
}

fn forget_phone_state(name: &str) -> Result<()> {
    for path in [phone_state_path(name)?, presence_path(name)?] {
        match fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error).with_context(|| format!("removing {}", path.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

struct TemporaryFile(PathBuf);

impl TemporaryFile {
    fn create(content: &[u8]) -> Result<Self> {
        let path = directory()?.join(format!("{}.tmp", unique_id()));
        fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        drop(fs::remove_file(&self.0));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use serde_json::json;

    use super::{Address, Key};

    const ADDRESS: Address<'_> = Address {
        sender: "phone-1",
        recipient: "laptop",
        message_id: "example-1",
    };

    fn counting<const LENGTH: usize>(first: u8) -> [u8; LENGTH] {
        std::array::from_fn(|index| first.saturating_add(u8::try_from(index).unwrap()))
    }

    #[test]
    fn the_documented_envelope_opens_and_is_reproduced() {
        let documentation = include_str!("../../relay/README.md");
        let expected = documentation
            .lines()
            .find(|line| line.starts_with("53435231"))
            .unwrap();
        let digits = expected.chars().map(|digit| digit.to_digit(16).unwrap());
        let bytes = digits
            .collect::<Vec<_>>()
            .chunks(2)
            .map(|pair| u8::try_from((pair[0] << 4) | pair[1]).unwrap())
            .collect::<Vec<_>>();
        let key = Key(counting(0));
        let clear = key.open(ADDRESS, &bytes).unwrap();
        assert_eq!(
            String::from_utf8(clear).unwrap(),
            r#"{"v":1,"type":"share","text":"https://www.instagram.com/reel/EXAMPLE/"}"#
        );

        let message = json!({"a": 1});
        let sealed = key.seal_with(ADDRESS, &message, counting(0xa0)).unwrap();
        assert_eq!(sealed[..16], bytes[..16]);
        assert_eq!(key.open(ADDRESS, &sealed).unwrap(), br#"{"a":1}"#);
    }

    #[test]
    fn an_envelope_moved_to_another_address_or_altered_is_refused() {
        let key = Key(counting(0));
        let sealed = key.seal(ADDRESS, &json!({"v": 1})).unwrap();
        for address in [
            Address {
                sender: "phone-2",
                ..ADDRESS
            },
            Address {
                recipient: "phone-1",
                ..ADDRESS
            },
            Address {
                message_id: "example-2",
                ..ADDRESS
            },
        ] {
            assert!(key.open(address, &sealed).is_err());
        }
        let mut altered = sealed.clone();
        *altered.last_mut().unwrap() ^= 1;
        assert!(key.open(ADDRESS, &altered).is_err());
        assert!(Key(counting(1)).open(ADDRESS, &sealed).is_err());
        assert!(key.open(ADDRESS, b"SCR1").is_err());
    }
}
