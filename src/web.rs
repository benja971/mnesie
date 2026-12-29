use std::fs;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::{Host, Url};

use crate::agent::AgentErrorCode;
use crate::resource::directory_size;

#[derive(Debug, Deserialize)]
pub struct Provenance {
    #[serde(default)]
    pub initial_url: String,
    pub final_url: String,
    #[serde(default)]
    pub redirect_chain: Vec<String>,
    pub browser: String,
}

pub enum Capture {
    Completed(Provenance),
    Cancelled,
}

#[derive(Debug, Deserialize)]
pub struct BinaryAcquisition {
    pub requested_url: String,
    pub final_url: String,
    pub mime: String,
    pub sha256: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub redirect_chain: Vec<String>,
    #[serde(skip)]
    pub path: PathBuf,
}

/// Ce que la requête demande : un fichier, ou une page comme l'ouvre un navigateur.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    File,
    Page,
}

pub fn acquire_binary<F>(
    url: &str,
    staging: &Path,
    deadline: SystemTime,
    disk_byte_limit: u64,
    download_byte_limit: u64,
    is_cancelled: F,
) -> Result<BinaryAcquisition>
where
    F: Fn() -> Result<bool>,
{
    let limits = (disk_byte_limit, download_byte_limit);
    acquire(Request::File, url, staging, deadline, limits, is_cancelled)
}

/// Lit le HTML d'une page sans l'afficher. Instagram ne met les données d'un profil
/// que dans la réponse à une ouverture de page.
pub fn acquire_page<F>(
    url: &str,
    staging: &Path,
    deadline: SystemTime,
    disk_byte_limit: u64,
    download_byte_limit: u64,
    is_cancelled: F,
) -> Result<BinaryAcquisition>
where
    F: Fn() -> Result<bool>,
{
    let limits = (disk_byte_limit, download_byte_limit);
    acquire(Request::Page, url, staging, deadline, limits, is_cancelled)
}

fn acquire<F>(
    request: Request,
    url: &str,
    staging: &Path,
    deadline: SystemTime,
    (disk_byte_limit, download_byte_limit): (u64, u64),
    is_cancelled: F,
) -> Result<BinaryAcquisition>
where
    F: Fn() -> Result<bool>,
{
    validate_public_url(url)?;
    let output_dir = staging.join("binary-acquisition");
    fs::create_dir_all(&output_dir).with_context(|| {
        format!(
            "creating binary acquisition staging directory {}",
            output_dir.display()
        )
    })?;
    let mut command = isolated_web_command("scriptor-binary-acquirer");
    command
        .process_group(0)
        .args(["--url", url, "--output-dir"])
        .arg(&output_dir)
        .args(["--max-download-bytes", &download_byte_limit.to_string()])
        .args((request == Request::Page).then_some("--as-page"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().context("launching binary acquirer")?;
    if supervise(
        &mut child,
        staging,
        deadline,
        disk_byte_limit,
        &is_cancelled,
    )? == Supervision::Cancelled
    {
        bail!("binary acquisition cancelled");
    }
    let output = child
        .wait_with_output()
        .context("collecting binary acquirer output")?;
    if !output.status.success() {
        bail!(
            "binary acquirer failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let mut acquired: BinaryAcquisition = serde_json::from_slice(
        &fs::read(output_dir.join("metadata.json"))
            .context("reading binary acquisition metadata")?,
    )
    .context("parsing binary acquisition metadata")?;
    if acquired.requested_url != url {
        bail!("binary acquisition requested URL does not match");
    }
    validate_public_url(&acquired.final_url).context("validating binary redirect target")?;
    acquired.path = output_dir.join("payload");
    let size = fs::metadata(&acquired.path)
        .context("reading acquired binary metadata")?
        .len();
    if size != acquired.size_bytes || size > download_byte_limit {
        bail!("binary acquisition size does not match its metadata");
    }
    let mut file = fs::File::open(&acquired.path).context("opening acquired binary")?;
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 8192];
    loop {
        let read = file.read(&mut buffer).context("hashing acquired binary")?;
        if read == 0 {
            break;
        }
        hash.update(
            buffer
                .get(..read)
                .context("reading acquired binary buffer")?,
        );
    }
    if format!("{:x}", hash.finalize()) != acquired.sha256 {
        bail!("binary acquisition hash does not match its metadata");
    }
    Ok(acquired)
}

pub fn capture<F>(
    url: &str,
    staging: &Path,
    deadline: SystemTime,
    disk_byte_limit: u64,
    download_byte_limit: u64,
    renderer: Option<&str>,
    is_cancelled: F,
) -> Result<Capture>
where
    F: Fn() -> Result<bool>,
{
    validate_public_url(url)?;
    let browsers = renderer.map_or_else(|| vec!["firefox", "chromium"], |renderer| vec![renderer]);
    let mut completed = false;
    for browser in browsers {
        let mut command = isolated_web_command("scriptor-page-renderer");
        command
            .process_group(0)
            .args(["--browser", browser, "--url", url, "--output-dir"])
            .arg(staging)
            .arg("--max-output-bytes")
            .arg(disk_byte_limit.to_string())
            .arg("--max-download-bytes")
            .arg(download_byte_limit.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .context("launching Playwright page renderer")?;
        if supervise(
            &mut child,
            staging,
            deadline,
            disk_byte_limit,
            &is_cancelled,
        )? == Supervision::Cancelled
        {
            return Ok(Capture::Cancelled);
        }
        let renderer_output = child
            .wait_with_output()
            .context("collecting page renderer output")?;
        if renderer_output.status.success() {
            completed = true;
            break;
        }
        let stderr = String::from_utf8_lossy(&renderer_output.stderr);
        if should_retry_with_chromium(browser, &stderr) {
            continue;
        }
        if let Some(code) = renderer_error_code(&stderr) {
            return Err(crate::agent::coded_error(code, stderr.trim()));
        }
        bail!(
            "page renderer failed (exit code {:?}): {}",
            renderer_output.status.code(),
            stderr.trim()
        );
    }
    if !completed {
        bail!("all PageRenderers are unavailable");
    }
    let provenance: Provenance = serde_json::from_slice(
        &fs::read(staging.join("provenance.json")).context("reading Web provenance")?,
    )
    .context("parsing Web provenance")?;
    if let Some(renderer) = renderer
        && provenance.browser != renderer
    {
        bail!("page renderer did not use requested renderer {renderer}");
    }
    validate_public_url(&provenance.final_url).context("validating final redirect target")?;
    let paths = if provenance.browser == "lightpanda" {
        vec![
            staging.join("proofs/dom.html"),
            staging.join("extractions/page.md"),
        ]
    } else {
        vec![
            staging.join("proofs/dom.html"),
            staging.join("proofs/screenshot.png"),
            staging.join("extractions/page.md"),
            staging.join("discoveries.json"),
        ]
    };
    for path in paths {
        if !path.is_file() {
            bail!("page renderer did not produce {}", path.display());
        }
    }
    Ok(Capture::Completed(provenance))
}

fn renderer_error_code(stderr: &str) -> Option<AgentErrorCode> {
    stderr.lines().find_map(|line| {
        let code = line.split_once(':').map_or(line, |(code, _)| code).trim();
        AgentErrorCode::from_renderer_code(code)
    })
}

fn should_retry_with_chromium(browser: &str, stderr: &str) -> bool {
    browser == "firefox"
        && renderer_error_code(stderr) == Some(AgentErrorCode::RendererFirefoxUnavailable)
}

fn isolated_web_command(program: &str) -> Command {
    let mut command = Command::new(program);
    command.env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", path);
    }
    command
}

#[derive(Debug, PartialEq, Eq)]
enum Supervision {
    Exited,
    Cancelled,
}

/// Attend la fin d'un Provider Web. Toute autre issue, erreur comprise, arrête
/// son groupe de processus : sinon il tournerait sans limite de durée.
fn supervise(
    child: &mut Child,
    staging: &Path,
    deadline: SystemTime,
    disk_byte_limit: u64,
    is_cancelled: &dyn Fn() -> Result<bool>,
) -> Result<Supervision> {
    let outcome = poll_until_exit(child, staging, deadline, disk_byte_limit, is_cancelled);
    if !matches!(outcome, Ok(Supervision::Exited)) {
        terminate_process_group(child)?;
        child.wait().context("reaping stopped Web Provider")?;
    }
    outcome
}

fn poll_until_exit(
    child: &mut Child,
    staging: &Path,
    deadline: SystemTime,
    disk_byte_limit: u64,
    is_cancelled: &dyn Fn() -> Result<bool>,
) -> Result<Supervision> {
    loop {
        if is_cancelled()? {
            return Ok(Supervision::Cancelled);
        }
        if SystemTime::now() >= deadline {
            bail!("Capture exceeds safe-web@1 duration budget");
        }
        if directory_size(staging)? > disk_byte_limit {
            bail!("Capture exceeds safe-web@1 disk budget");
        }
        if child
            .try_wait()
            .context("checking Web Provider status")?
            .is_some()
        {
            return Ok(Supervision::Exited);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn terminate_process_group(child: &Child) -> Result<()> {
    let pid = i32::try_from(child.id()).context("converting page renderer PID")?;
    match killpg(Pid::from_raw(pid), Signal::SIGKILL) {
        Ok(()) | Err(Errno::ESRCH) => Ok(()),
        Err(error) => Err(error).context("stopping page renderer process group"),
    }
}

pub fn validate_public_url(value: &str) -> Result<()> {
    let url = Url::parse(value).with_context(|| format!("parsing Web URL `{value}`"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(crate::agent::coded_error(
            AgentErrorCode::UrlSchemeRefused,
            "only HTTP(S) URLs are permitted",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(crate::agent::coded_error(
            AgentErrorCode::UrlCredentialsRefused,
            "URLs with credentials are not permitted",
        ));
    }
    let host = url.host_str().ok_or_else(|| {
        crate::agent::coded_error(AgentErrorCode::UrlHostRefused, "URL has no host")
    })?;
    if has_private_host(&url) {
        return Err(crate::agent::coded_error(
            AgentErrorCode::PrivateTargetRefused,
            format!("{host} is not a public target"),
        ));
    }
    if !matches!(url.host(), Some(Host::Domain(_))) {
        return Ok(());
    }
    let port = url
        .port_or_known_default()
        .context("resolving Web URL port")?;
    let addresses = (host, port).to_socket_addrs().map_err(|error| {
        crate::agent::coded_error(AgentErrorCode::DnsResolutionFailed, error.to_string())
    })?;
    let mut found = false;
    for address in addresses {
        found = true;
        if is_private_ip(address.ip()) {
            return Err(crate::agent::coded_error(
                AgentErrorCode::PrivateTargetRefused,
                format!("{host} resolves to a non-public address"),
            ));
        }
    }
    if !found {
        return Err(crate::agent::coded_error(
            AgentErrorCode::DnsResolutionFailed,
            format!("{host} has no address"),
        ));
    }
    Ok(())
}

/// Vrai si l'adresse vise cette machine ou un réseau local, sans lire le DNS.
pub fn has_private_host(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => is_private_ip(IpAddr::V4(ip)),
        Some(Host::Ipv6(ip)) => is_private_ip(IpAddr::V6(ip)),
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost" || name.ends_with(".localhost")
        }
        None => false,
    }
}

fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let octets = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_documentation()
                || ip.is_multicast()
                || octets[0] == 0
                || octets[0] >= 240
                || octets[..3] == [192, 0, 0]
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
                || (octets[0] == 198 && matches!(octets[1], 18 | 19))
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.segments()[0] & 0xffc0 == 0xfec0
                || ip.segments().get(..2) == Some(&[0x2001, 0x0db8])
                || ip.segments().get(..3) == Some(&[0x64, 0xff9b, 1])
                || ipv6_embedded_private(ip)
        }
    }
}

/// Une adresse IPv4 se cache dans une IPv6 compatible, mappée, NAT64 ou 6to4.
fn ipv6_embedded_private(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    let embedded = match segments {
        [0, 0, 0, 0, 0, 0 | 0xffff, high, low]
        | [0x64, 0xff9b, 0, 0, 0, 0, high, low]
        | [0x2002, high, low, ..] => Some((high, low)),
        _ => None,
    };
    embedded.is_some_and(|(high, low)| {
        let [first, second] = high.to_be_bytes();
        let [third, fourth] = low.to_be_bytes();
        is_private_ip(IpAddr::V4(Ipv4Addr::new(first, second, third, fourth)))
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use crate::agent::AgentErrorCode;

    use super::{renderer_error_code, should_retry_with_chromium, validate_public_url};

    #[test]
    fn refuses_non_http_private_and_credentialed_urls_before_renderer() {
        for url in [
            "file:///etc/passwd",
            "http://127.0.0.1/",
            "http://[::1]/",
            "http://[::127.0.0.1]/",
            "http://[::7f00:1]/",
            "http://[::ffff:169.254.169.254]/latest/meta-data/",
            "http://[::ffff:172.16.0.1]/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/",
            "http://198.18.0.1/",
            "http://0.1.2.3/",
            "http://192.0.0.8/",
            "http://255.255.255.255/",
            "http://[64:ff9b::a00:1]/",
            "http://[2002:c0a8:101::1]/",
            "http://[fe90::1]/",
            "http://2130706433/",
            "http://user:secret@example.com/",
        ] {
            assert!(validate_public_url(url).is_err(), "{url} must be refused");
        }
        for url in ["http://93.184.216.34/", "http://[2606:2800:220:1::1]/"] {
            assert!(validate_public_url(url).is_ok(), "{url} must be accepted");
        }
    }

    #[test]
    fn preserves_machine_readable_renderer_refusals() {
        assert_eq!(
            renderer_error_code("web_private_target_refused\n"),
            Some(AgentErrorCode::PrivateTargetRefused)
        );
        assert_eq!(
            renderer_error_code("web_renderer_chromium_unavailable: browser missing\n"),
            Some(AgentErrorCode::RendererChromiumUnavailable)
        );
    }

    #[test]
    fn retries_only_the_unavailable_firefox_renderer() {
        assert!(should_retry_with_chromium(
            "firefox",
            "web_renderer_firefox_unavailable: browser missing"
        ));
        assert!(!should_retry_with_chromium(
            "firefox",
            "web_navigation_failed: 503"
        ));
        assert!(!should_retry_with_chromium(
            "chromium",
            "web_renderer_firefox_unavailable: browser missing"
        ));
    }
}
