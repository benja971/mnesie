//! Le compte Linux qui appelle le serveur local.
//!
//! Le noyau note le propriétaire de chaque socket. Rien à fournir, donc, pour la fenêtre, un
//! navigateur ou `curl`. Un cookie ne conviendrait pas : `localhost` le rend à tous ses ports.

use std::io::ErrorKind;
use std::net::SocketAddrV4;
use std::{fs, io};

use anyhow::{Context, Result, bail};
use axum::extract::connect_info::Connected;
use axum::serve::IncomingStream;
use nix::unistd::geteuid;
use tokio::net::{TcpListener, TcpStream};

/// Un navigateur peut joindre `127.0.0.1` par un socket IPv6.
const TABLES: [&str; 2] = ["/proc/net/tcp", "/proc/net/tcp6"];
/// Une lecture peut sauter une ligne quand d'autres connexions se ferment en même temps.
const READS: usize = 3;
const ESTABLISHED: &str = "01";
/// Un socket que plus aucun programme ne tient. Son propriétaire affiché ne veut rien dire.
const NO_INODE: &str = "0";
/// Le noyau montre ainsi tout compte inconnu de l'espace de noms courant.
const OVERFLOW_UID: u32 = 65534;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Caller {
    /// Le compte Linux qui a lancé Mnésie.
    Owner,
    /// Un autre compte, ou un compte impossible à établir.
    Stranger,
}

impl Caller {
    const fn of(uid: u32, own: u32) -> Self {
        if uid == own && uid != OVERFLOW_UID {
            Self::Owner
        } else {
            Self::Stranger
        }
    }
}

impl Connected<IncomingStream<'_, TcpListener>> for Caller {
    /// Appelé à l'arrivée de la connexion, avant toute requête.
    fn connect_info(stream: IncomingStream<'_, TcpListener>) -> Self {
        identify(stream.io()).unwrap_or_else(|error| {
            eprintln!("Connexion refusée, compte inconnu : {error:#}");
            Self::Stranger
        })
    }
}

fn identify(stream: &TcpStream) -> Result<Caller> {
    let (client, server) = match (stream.peer_addr()?, stream.local_addr()?) {
        (std::net::SocketAddr::V4(client), std::net::SocketAddr::V4(server)) => (client, server),
        (client, _) => bail!("{client} n'est pas une adresse IPv4"),
    };
    for _ in 0..READS {
        for table in TABLES {
            let sockets = read_if_present(table).with_context(|| format!("reading {table}"))?;
            if let Some(uid) = socket_uid(&sockets, client, server) {
                // Une connexion coupée libère son port. Encore là, c'est bien elle qui a été lue.
                stream.peer_addr().context("connexion coupée")?;
                return Ok(Caller::of(uid, geteuid().as_raw()));
            }
        }
    }
    bail!("{client} n'est plus connecté")
}

/// Sans IPv6, le noyau n'a pas de seconde table.
fn read_if_present(table: &str) -> io::Result<String> {
    match fs::read_to_string(table) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        content => content,
    }
}

/// Le compte du socket ouvert de `client` vers `server`.
fn socket_uid(sockets: &str, client: SocketAddrV4, server: SocketAddrV4) -> Option<u32> {
    let pairs = [hex, mapped_hex].map(|write| (write(client), write(server)));
    let is_pair = |local: &str, remote: &str| {
        pairs
            .iter()
            .any(|(client, server)| local == client && remote == server)
    };
    sockets.lines().find_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        match fields.as_slice() {
            [_, local, remote, state, _, _, _, uid, _, inode, ..]
                if *state == ESTABLISHED && *inode != NO_INODE && is_pair(local, remote) =>
            {
                uid.parse().ok()
            }
            _ => None,
        }
    })
}

/// L'écriture du noyau : l'adresse telle qu'en mémoire, lue comme un entier.
fn hex(address: SocketAddrV4) -> String {
    let ip = u32::from_ne_bytes(address.ip().octets());
    format!("{ip:08X}:{:04X}", address.port())
}

/// La même adresse, écrite `::ffff:127.0.0.1`.
fn mapped_hex(address: SocketAddrV4) -> String {
    let prefix = u32::from_ne_bytes([0, 0, 0xff, 0xff]);
    format!("{:016X}{prefix:08X}{}", 0, hex(address))
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "un test doit échouer bruyamment")]
mod tests {
    use std::net::{Ipv4Addr, SocketAddrV4};

    use super::{Caller, OVERFLOW_UID, identify, socket_uid};

    const CLIENT: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0x950A);
    const SERVER: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0x20E4);
    const HEADER: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when \
                          retrnsmt   uid  timeout inode";

    fn line(local: &str, remote: &str, state: &str, uid: &str, inode: &str) -> String {
        format!(
            "{HEADER}\n   7: {local} {remote} {state} 00000000:00000000 00:00000000 00000000  \
             {uid}        0 {inode} 2 000000008bec1c03 20 0 0 10 -1\n"
        )
    }

    fn found(local: &str, remote: &str, state: &str, uid: &str, inode: &str) -> Option<u32> {
        socket_uid(&line(local, remote, state, uid, inode), CLIENT, SERVER)
    }

    const IP: &str = "0100007F";
    const MAPPED: &str = "0000000000000000FFFF00000100007F";

    #[test]
    fn the_client_side_of_a_connection_gives_its_account() {
        for ip in [IP, MAPPED] {
            let (client, server) = (format!("{ip}:950A"), format!("{ip}:20E4"));
            assert_eq!(found(&client, &server, "01", "1000", "7469"), Some(1000));
            // Le côté du serveur porte toujours le compte du serveur.
            assert_eq!(found(&server, &client, "01", "1000", "7469"), None);
        }
    }

    #[test]
    fn a_closing_orphan_or_unreadable_socket_has_no_account() {
        let (client, server) = (format!("{IP}:950A"), format!("{IP}:20E4"));
        for state in ["02", "04", "05", "06", "08"] {
            assert_eq!(found(&client, &server, state, "1000", "7469"), None);
        }
        assert_eq!(found(&client, &server, "01", "1000", "0"), None);
        assert_eq!(found(&client, &server, "01", "moi", "7469"), None);
        assert_eq!(
            found(&format!("{IP}:950B"), &server, "01", "1000", "1"),
            None
        );
        assert_eq!(socket_uid("", CLIENT, SERVER), None);
        assert_eq!(socket_uid(&format!("7: {client}"), CLIENT, SERVER), None);
    }

    #[tokio::test]
    async fn a_live_connection_is_identified_and_a_cut_one_is_not() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = tokio::net::TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        assert_eq!(identify(&stream).unwrap(), Caller::Owner);

        client.set_zero_linger().unwrap();
        drop(client);
        identify(&stream).unwrap_err();
    }

    #[test]
    fn only_a_known_and_same_account_is_the_owner() {
        assert_eq!(Caller::of(1000, 1000), Caller::Owner);
        assert_eq!(Caller::of(1001, 1000), Caller::Stranger);
        assert_eq!(Caller::of(0, 1000), Caller::Stranger);
        assert_eq!(Caller::of(OVERFLOW_UID, OVERFLOW_UID), Caller::Stranger);
    }
}
