// SPDX-License-Identifier: GPL-3.0-or-later
//! Dove stanno i dati: sempre accanto al programma (portatile), mai nelle cartelle di Windows.

use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub fn cartella_eseguibile() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Per le prove si può indicare un'altra cartella con SIMPLE_ROBOCOPY_DATA_DIR
pub fn cartella_dati() -> PathBuf {
    if let Ok(p) = std::env::var("SIMPLE_ROBOCOPY_DATA_DIR") {
        return PathBuf::from(p);
    }
    cartella_eseguibile()
}

/// Profili, connessioni ai NAS e impostazioni
pub fn file_dati() -> PathBuf {
    cartella_dati().join("simple-robocopy.json")
}

/// Le copie fatte (gestito solo dal programma, così una copia pianificata non perde niente)
pub fn file_cronologia() -> PathBuf {
    cartella_dati().join("cronologia.json")
}

/// I registri di Robocopy, uno per copia
pub fn cartella_registri() -> PathBuf {
    cartella_dati().join("registri")
}

/// Il file, o una stringa vuota se non c'è
pub fn leggi(percorso: &Path) -> String {
    std::fs::read_to_string(percorso).unwrap_or_default()
}

/// Scrive in un file provvisorio e poi lo rinomina: un file a metà non esiste mai
pub fn scrivi(percorso: &Path, testo: &str) -> std::io::Result<()> {
    if let Some(d) = percorso.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut tmp = percorso.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, testo)?;
    std::fs::rename(&tmp, percorso)
}

/// Data e ora locali: «20261113-164547» (per i nomi dei file) e «2026-11-13 16:45:47»
pub fn adesso() -> (String, String) {
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    (
        format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond),
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond),
    )
}

/// Un nome utilizzabile in un nome di file
pub fn nome_sicuro(nome: &str) -> String {
    let s: String = nome
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(40)
        .collect();
    if s.trim_matches('_').is_empty() {
        "copia".into()
    } else {
        s
    }
}

/// Aggiunge una voce alla cronologia (le ultime 300)
pub fn cronologia_aggiungi(voce: serde_json::Value) {
    let mut elenco: Vec<serde_json::Value> = serde_json::from_str(&leggi(&file_cronologia())).unwrap_or_default();
    elenco.push(voce);
    if elenco.len() > 300 {
        let da_togliere = elenco.len() - 300;
        elenco.drain(0..da_togliere);
    }
    let _ = scrivi(&file_cronologia(), &serde_json::to_string(&elenco).unwrap_or_else(|_| "[]".into()));
}
