//! Enferme les outils qui lisent des contenus reçus d'Internet : `ffmpeg`, `yt-dlp`,
//! `tesseract` et les lecteurs de PDF. Une faille chez l'un d'eux ne donne ainsi ni la
//! bibliothèque, ni les clés, ni le reste du dossier personnel.
//!
//! Le noyau applique les règles (Landlock et seccomp), sans droit particulier : elles valent
//! aussi dans l'`AppImage`, là où Ubuntu refuse les espaces de noms. Elles portent sur un fil
//! d'exécution à part, dont le processus lancé hérite. Voir `docs/security/outils-enfermes.md`.

use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Once;
use std::thread;

use anyhow::{Context, Result, anyhow};
use landlock::{
    ABI, Access, AccessFs, AccessNet, NetPort, Ruleset, RulesetAttr, RulesetCreatedAttr,
    RulesetStatus, Scope, path_beneath_rules,
};
use nix::libc;
use seccompiler::{
    SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
};
use url::Url;

use crate::unique_id::unique_id;

/// Dernière version de Landlock dont les règles servent ici. Un noyau plus ancien applique
/// celles qu'il connaît.
const RULES: ABI = ABI::V6;

/// Programmes, bibliothèques et réglages du système. Rien du dossier personnel.
const SYSTEM: [&str; 12] = [
    "/nix/store",
    "/usr",
    "/opt",
    "/bin",
    "/sbin",
    "/lib",
    "/lib64",
    "/etc",
    "/proc",
    "/sys/devices/system/cpu",
    "/dev/urandom",
    "/dev/zero",
];
/// Posé par `packaging/appimage/relocate.py` à la racine des paquets de l'`AppImage`.
const APPIMAGE_MARKER: &str = ".mnesie-store";

/// Le reste de l'environnement peut porter des clés, ou l'adresse du bus de session.
const KEPT_VARIABLES: [&str; 12] = [
    "PATH",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "LD_LIBRARY_PATH",
    "TESSDATA_PREFIX",
    "SSL_CERT_FILE",
    "NIX_SSL_CERT_FILE",
    "OMP_THREAD_LIMIT",
    "no_proxy",
    "NO_PROXY",
];
const PROXY_VARIABLES: [&str; 6] = [
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
];
/// Le web et les noms de domaine. Les services de ce PC, dont celui de Mnésie, écoutent ailleurs.
const WEB_PORTS: [u16; 3] = [80, 443, 53];

/// Le type d'un socket, sans les options qui l'accompagnent.
const SOCKET_TYPE: u64 = 0xf;
const X32_CALL: i64 = 0x4000_0000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Network {
    None,
    Web,
}

/// Un outil enfermé. `home` doit vivre aussi longtemps que lui.
pub struct Confined {
    pub child: Child,
    pub home: Home,
}

/// Lance `command`. Il lit le système et les fichiers donnés en arguments, et n'écrit que
/// dans `writable`.
pub fn spawn(command: &mut Command, writable: Option<&Path>, network: Network) -> Result<Confined> {
    let program = command.get_program().to_string_lossy().into_owned();
    let home = Home::create()?;
    clean_environment(command, &home.0, network);
    let readable = readable(command, network);
    let writable = writable
        .into_iter()
        .map(Path::to_path_buf)
        .chain([home.0.clone(), PathBuf::from("/dev/null")])
        .collect::<Vec<_>>();
    let ports = ports(command, network);
    let child = thread::scope(|scope| {
        thread::Builder::new()
            .spawn_scoped(scope, || {
                restrict_files(&readable, &writable, &ports)
                    .context("restricting the files of a tool")?;
                restrict_calls(network).context("restricting the system calls of a tool")?;
                command.spawn().context("starting the process")
            })
            .context("starting a thread")?
            .join()
            .map_err(|_| anyhow!("confining a tool"))?
    })
    .with_context(|| format!("launching `{program}`"))?;
    Ok(Confined { child, home })
}

/// Lance `command` et attend sa fin.
pub fn output(command: &mut Command, writable: Option<&Path>, network: Network) -> Result<Output> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let Confined { child, home: _home } = spawn(command, writable, network)?;
    child
        .wait_with_output()
        .context("waiting for a confined tool")
}

/// Dossier personnel vide d'un outil, effacé avec cette valeur.
pub struct Home(PathBuf);

impl Home {
    fn create() -> Result<Self> {
        let path = env::temp_dir().join(format!("mnesie-outil-{}", unique_id()));
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .with_context(|| format!("creating {}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("dossier {} non effacé : {error}", self.0.display());
        }
    }
}

fn clean_environment(command: &mut Command, home: &Path, network: Network) {
    let chosen = command
        .get_envs()
        .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
        .collect::<Vec<(OsString, OsString)>>();
    let inherited = |names: &[&'static str]| {
        names
            .iter()
            .filter_map(|name| Some((*name, env::var_os(name)?)))
            .collect::<Vec<_>>()
    };
    command
        .env_clear()
        .envs(inherited(&KEPT_VARIABLES))
        .env("HOME", home)
        .env("TMPDIR", home);
    if network == Network::Web {
        command.envs(inherited(&PROXY_VARIABLES));
    }
    command.envs(chosen);
}

/// Ports que l'outil peut joindre : ceux du web, et ceux des proxys qu'il garde.
fn ports(command: &Command, network: Network) -> Vec<u16> {
    if network == Network::None {
        return Vec::new();
    }
    let proxies = command
        .get_envs()
        .filter(|(name, _)| PROXY_VARIABLES.iter().any(|proxy| name == proxy))
        .filter_map(|(_, address)| proxy_port(address?.to_str()?));
    WEB_PORTS.into_iter().chain(proxies).collect()
}

/// `curl` et `yt-dlp` acceptent une adresse sans `http://`.
fn proxy_port(address: &str) -> Option<u16> {
    let proxy = if address.contains("://") {
        Url::parse(address).ok()?
    } else {
        Url::parse(&format!("http://{address}")).ok()?
    };
    proxy
        .port_or_known_default()
        .or_else(|| proxy.scheme().starts_with("socks").then_some(1080))
}

fn readable(command: &Command, network: Network) -> Vec<PathBuf> {
    let path = command
        .get_envs()
        .find_map(|(name, value)| (name == "PATH").then_some(value?.to_owned()))
        .unwrap_or_default();
    let directory = command
        .get_current_dir()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let named = command
        .get_args()
        .map(|argument| directory.join(argument))
        .filter(|path| path.is_file());
    let certificates = command
        .get_envs()
        .filter(|(name, _)| {
            name.to_str()
                .is_some_and(|name| name.ends_with("SSL_CERT_FILE"))
        })
        .filter_map(|(_, value)| value.map(PathBuf::from));
    // Souvent un lien vers `/run`.
    let resolver = (network == Network::Web).then(|| PathBuf::from("/etc/resolv.conf"));
    SYSTEM
        .into_iter()
        .map(PathBuf::from)
        .chain(env::split_paths(&path).filter(|directory| is_program_directory(directory)))
        .chain(python_environment(command.get_program(), &path))
        .chain(appimage_store())
        .chain(named)
        .chain(certificates)
        .chain(resolver)
        .filter(|path| path.exists())
        .collect()
}

/// Un `PATH` mal réglé peut contenir le dossier personnel lui-même.
fn is_program_directory(directory: &Path) -> bool {
    directory.is_absolute() && !dirs::home_dir().is_some_and(|home| home.starts_with(directory))
}

/// `pipx` ne met qu'un lien dans le `PATH`. Le programme a besoin du dossier où il mène.
fn python_environment(program: &OsStr, path: &OsStr) -> Option<PathBuf> {
    let program = env::split_paths(path)
        .map(|directory| directory.join(program))
        .find(|candidate| candidate.is_file())?
        .canonicalize()
        .ok()?;
    let environment = program.parent()?.parent()?;
    environment
        .join("pyvenv.cfg")
        .is_file()
        .then(|| environment.to_path_buf())
}

fn appimage_store() -> Option<PathBuf> {
    let executable = env::current_exe().ok()?;
    executable
        .ancestors()
        .find(|directory| directory.join(APPIMAGE_MARKER).exists())
        .map(Path::to_path_buf)
}

fn restrict_files(readable: &[PathBuf], writable: &[PathBuf], ports: &[u16]) -> Result<()> {
    static REPORT: Once = Once::new();
    let status = Ruleset::default()
        .handle_access(AccessFs::from_all(RULES))?
        .handle_access(AccessNet::from_all(RULES))?
        // Ni signal, ni socket abstrait vers un processus d'à côté.
        .scope(Scope::from_all(RULES))?
        .create()?
        .add_rules(path_beneath_rules(readable, AccessFs::from_read(RULES)))?
        .add_rules(path_beneath_rules(writable, AccessFs::from_all(RULES)))?
        .add_rules(ports.iter().map(|port| {
            Ok::<_, landlock::RulesetError>(NetPort::new(*port, AccessNet::ConnectTcp))
        }))?
        .restrict_self()?;
    if status.ruleset == RulesetStatus::NotEnforced {
        REPORT.call_once(|| {
            eprintln!("ce noyau n'a pas Landlock : les outils peuvent lire et écrire tes fichiers");
        });
    }
    Ok(())
}

/// Ce que Landlock laisse passer : l'UDP, MPTCP, et les sockets Unix, dont le bus de session,
/// par lequel un programme en lance un autre hors de ces règles.
fn restrict_calls(network: Network) -> Result<()> {
    let sockets = match network {
        Network::None => Vec::new(),
        Network::Web => vec![
            SeccompRule::new(
                [libc::AF_INET, libc::AF_INET6, libc::AF_NETLINK]
                    .into_iter()
                    .map(|family| argument(0, SeccompCmpOp::Ne, family))
                    .collect::<Result<_>>()?,
            )?,
            when(2, SeccompCmpOp::Eq, libc::IPPROTO_MPTCP)?,
        ],
    };
    // Ces envois ouvrent une connexion sans passer par `connect`.
    let fast_open = |position| {
        let flag = u64::try_from(libc::MSG_FASTOPEN).context("converting a flag")?;
        when(position, SeccompCmpOp::MaskedEq(flag), libc::MSG_FASTOPEN)
    };
    let rules = [
        (libc::SYS_socket, sockets),
        // Une paire en datagrammes peut ensuite écrire à un autre socket Unix.
        (
            libc::SYS_socketpair,
            vec![when(
                1,
                SeccompCmpOp::MaskedEq(SOCKET_TYPE),
                libc::SOCK_DGRAM,
            )?],
        ),
        (libc::SYS_sendto, vec![fast_open(3)?]),
        (libc::SYS_sendmsg, vec![fast_open(2)?]),
        (libc::SYS_sendmmsg, vec![fast_open(3)?]),
        // Il ouvrirait un socket sans passer par `socket`.
        (libc::SYS_io_uring_setup, Vec::new()),
        // Avant Linux 6.2, Landlock laisse vider n'importe quel fichier par son chemin.
        (libc::SYS_truncate, Vec::new()),
    ];
    // Les mêmes appels ont un second numéro sur les noyaux x86 qui acceptent x32.
    let twice = rules
        .iter()
        .map(|(call, rules)| (call | X32_CALL, rules.clone()))
        .chain(rules.iter().cloned())
        .collect::<BTreeMap<_, _>>();
    let filter = SeccompFilter::new(
        twice,
        SeccompAction::Allow,
        SeccompAction::Errno(libc::EPERM.unsigned_abs()),
        env::consts::ARCH.try_into()?,
    )?;
    let program: seccompiler::BpfProgram = filter.try_into()?;
    Ok(seccompiler::apply_filter(&program)?)
}

fn when(position: u8, comparison: SeccompCmpOp, value: i32) -> Result<SeccompRule> {
    Ok(SeccompRule::new(vec![argument(
        position, comparison, value,
    )?])?)
}

fn argument(position: u8, comparison: SeccompCmpOp, value: i32) -> Result<SeccompCondition> {
    let value = u64::try_from(value).context("converting a system call argument")?;
    Ok(SeccompCondition::new(
        position,
        SeccompCmpArgLen::Dword,
        comparison,
        value,
    )?)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::fs;
    use std::net::{TcpListener, UdpSocket};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::os::unix::net::{UnixDatagram, UnixListener, UnixStream};
    use std::path::Path;
    use std::process::Command;

    use assert_fs::TempDir;

    use super::{Network, is_program_directory, output, proxy_port, restrict_calls};

    /// Les règles restent sur le fil qui les pose.
    fn under(network: Network, attempt: impl FnOnce() -> bool + Send + 'static) -> bool {
        std::thread::spawn(move || {
            restrict_calls(network).unwrap();
            attempt()
        })
        .join()
        .unwrap()
    }

    fn sh(script: &str, arguments: &[&Path]) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script, "sh"]).args(arguments);
        command
    }

    fn succeeds(command: &mut Command, writable: Option<&Path>, network: Network) -> bool {
        output(command, writable, network).unwrap().status.success()
    }

    #[test]
    fn a_tool_reads_only_the_files_it_was_given() {
        let root = TempDir::new().unwrap();
        let (given, secret) = (root.path().join("video"), root.path().join("cle"));
        fs::write(&given, "contenu").unwrap();
        fs::write(&secret, "secret").unwrap();

        let read = output(&mut sh("cat \"$1\"", &[&given]), None, Network::None).unwrap();
        assert_eq!(read.stdout, b"contenu");
        let script = format!("cat '{}'", secret.display());
        assert!(!succeeds(&mut sh(&script, &[&given]), None, Network::None));
    }

    #[test]
    fn a_tool_writes_only_in_its_folder() {
        let root = TempDir::new().unwrap();
        let inside = root.path().join("travail");
        fs::create_dir(&inside).unwrap();
        let script = format!("echo a > '{}/a'", inside.display());
        assert!(succeeds(
            &mut sh(&script, &[]),
            Some(&inside),
            Network::None
        ));
        let script = format!("echo b > '{}/b'", root.path().display());
        assert!(!succeeds(
            &mut sh(&script, &[]),
            Some(&inside),
            Network::None
        ));
        assert!(!root.path().join("b").exists());
    }

    #[test]
    fn a_tool_changes_none_of_the_files_it_reads() {
        let root = TempDir::new().unwrap();
        let given = root.path().join("video");
        fs::write(&given, "contenu").unwrap();
        assert!(!succeeds(
            &mut sh("echo autre > \"$1\"", &[&given]),
            None,
            Network::Web
        ));
        assert_eq!(fs::read_to_string(&given).unwrap(), "contenu");
    }

    #[test]
    fn a_tool_has_an_empty_home_that_disappears() {
        let listed = output(
            &mut sh("echo a > ~/a && echo \"$HOME\"", &[]),
            None,
            Network::None,
        )
        .unwrap();
        assert!(listed.status.success());
        let home = String::from_utf8(listed.stdout).unwrap();
        assert!(!Path::new(home.trim()).exists());
    }

    #[test]
    fn a_tool_inherits_only_the_variables_it_needs() {
        // `cargo test` pose toujours cette variable.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let mut command = sh("echo \"[$CARGO_MANIFEST_DIR][$CHOISIE]\"", &[]);
        let read = output(command.env("CHOISIE", "oui"), None, Network::None).unwrap();
        assert_eq!(read.stdout, b"[][oui]\n");
    }

    #[test]
    fn a_tool_never_reaches_a_service_of_this_computer() {
        let root = TempDir::new().unwrap();
        let socket = root.path().join("bus");
        let _bus = UnixListener::bind(&socket).unwrap();
        let service = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", service.local_addr().unwrap());
        // 7 : connexion impossible. Sans les règles, `curl` attendrait une réponse (28).
        for network in [Network::None, Network::Web] {
            let mut tcp = Command::new("curl");
            tcp.args(["-q", "--noproxy", "*", "--max-time", "2", &url]);
            assert_eq!(
                output(&mut tcp, None, network).unwrap().status.code(),
                Some(7)
            );
            let mut unix = Command::new("curl");
            unix.args(["-q", "--max-time", "2", "--unix-socket"])
                .arg(&socket)
                .arg("http://localhost/");
            assert_eq!(
                output(&mut unix, None, network).unwrap().status.code(),
                Some(7)
            );
        }
    }

    #[test]
    fn only_a_web_tool_opens_a_socket_and_never_a_unix_one() {
        let udp = || UdpSocket::bind("127.0.0.1:0").is_ok();
        assert!(!under(Network::None, udp));
        assert!(under(Network::Web, udp));
        for network in [Network::None, Network::Web] {
            assert!(!under(network, || UnixDatagram::unbound().is_ok()));
            assert!(!under(network, || UnixDatagram::pair().is_ok()));
            // `node` et `deno` parlent ainsi à leurs propres processus.
            assert!(under(network, || UnixStream::pair().is_ok()));
        }
    }

    #[test]
    fn a_web_tool_reaches_its_proxy() {
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut command = Command::new("curl");
        command
            .args(["-q", "--max-time", "1", "http://example.invalid/"])
            .env("http_proxy", proxy.local_addr().unwrap().to_string())
            .env("no_proxy", "");
        // 28 : la connexion est faite, mais personne ne répond.
        assert_eq!(
            output(&mut command, None, Network::Web)
                .unwrap()
                .status
                .code(),
            Some(28)
        );
    }

    #[test]
    fn a_proxy_gives_its_port_even_without_a_scheme() {
        assert_eq!(proxy_port("http://proxy.lan:3128"), Some(3128));
        assert_eq!(proxy_port("proxy.lan:3128"), Some(3128));
        assert_eq!(proxy_port("http://proxy.lan"), Some(80));
        assert_eq!(proxy_port("socks5://proxy.lan"), Some(1080));
        assert_eq!(proxy_port(""), None);
    }

    #[test]
    fn the_personal_folder_never_counts_as_a_folder_of_programs() {
        let home = dirs::home_dir().unwrap();
        assert!(is_program_directory(&home.join("bin")));
        assert!(!is_program_directory(&home));
        assert!(!is_program_directory(home.parent().unwrap()));
        assert!(!is_program_directory(Path::new(".")));
    }

    #[test]
    fn a_tool_installed_by_pipx_reads_its_own_environment() {
        let root = TempDir::new().unwrap();
        let (bin, environment) = (root.path().join("bin"), root.path().join("venvs/outil"));
        fs::create_dir_all(environment.join("bin")).unwrap();
        fs::create_dir(&bin).unwrap();
        fs::write(environment.join("pyvenv.cfg"), "").unwrap();
        fs::write(environment.join("module"), "lu").unwrap();
        let program = environment.join("bin/outil");
        fs::write(
            &program,
            format!("#!/bin/sh\ncat '{}/module'\n", environment.display()),
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        symlink(&program, bin.join("outil")).unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        let read = output(Command::new("outil").env("PATH", path), None, Network::None).unwrap();
        assert_eq!(read.stdout, b"lu");
    }
}
