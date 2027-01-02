//! Faux binaires des tests unitaires.

use std::fs;
use std::path::Path;
use std::process::Command;

/// Écrit un script exécutable. La copie finale est faite par un autre processus :
/// un test parallèle qui lance un binaire au même moment hériterait sinon du
/// fichier ouvert en écriture, et Linux refuserait de l'exécuter (`ETXTBSY`).
pub fn write_executable(directory: &Path, name: &str, script: &str) {
    let source = directory.join(format!("{name}.source"));
    fs::write(&source, script).expect("writing fake binary source");
    let status = Command::new("install")
        .args(["-m", "755"])
        .arg(&source)
        .arg(directory.join(name))
        .status()
        .expect("launching install");
    assert!(status.success(), "installing fake binary {name}");
}
