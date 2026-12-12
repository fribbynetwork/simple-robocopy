// SPDX-License-Identifier: GPL-3.0-or-later
//! Collegamento diretto ai NAS (condivisioni SMB) e password cifrate con Windows (DPAPI).
//!
//! Robocopy sa lavorare solo con percorsi di Windows: cartelle locali e condivisioni di rete (`\\nas\cartella`).
//! Qui ci si limita a collegare la condivisione con utente e password, poi il percorso si usa come un altro.

use base64::Engine;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::NetworkManagement::WNet::{WNetAddConnection2W, NETRESOURCEW, RESOURCETYPE_DISK};
use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------- password cifrate (DPAPI)

/// Cifra con l'account di Windows dell'utente: nel file si salva solo il risultato. Un altro utente
/// (o un altro computer) non lo può decifrare.
pub fn cifra(testo: &str) -> Result<String, String> {
    if testo.is_empty() {
        return Ok(String::new());
    }
    unsafe {
        let dentro = CRYPT_INTEGER_BLOB { cbData: testo.len() as u32, pbData: testo.as_ptr() as *mut u8 };
        let mut fuori = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        if CryptProtectData(&dentro, null(), null(), null(), null(), 0, &mut fuori) == 0 {
            return Err("cifratura".into());
        }
        let v = std::slice::from_raw_parts(fuori.pbData, fuori.cbData as usize).to_vec();
        LocalFree(fuori.pbData as _);
        Ok(base64::engine::general_purpose::STANDARD.encode(v))
    }
}

pub fn decifra(base64_testo: &str) -> Result<String, String> {
    if base64_testo.is_empty() {
        return Ok(String::new());
    }
    let mut v = base64::engine::general_purpose::STANDARD
        .decode(base64_testo)
        .map_err(|_| "cifratura".to_string())?;
    unsafe {
        let dentro = CRYPT_INTEGER_BLOB { cbData: v.len() as u32, pbData: v.as_mut_ptr() };
        let mut fuori = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        if CryptUnprotectData(&dentro, null_mut(), null(), null(), null(), 0, &mut fuori) == 0 {
            return Err("decifratura".into());
        }
        let b = std::slice::from_raw_parts(fuori.pbData, fuori.cbData as usize).to_vec();
        LocalFree(fuori.pbData as _);
        String::from_utf8(b).map_err(|_| "decifratura".to_string())
    }
}

// ---------------------------------------------------------------- percorsi di rete

/// Il percorso è su un altro computer? (`\\nas\...` oppure un'unità collegata a una condivisione)
pub fn percorso_di_rete(p: &str) -> bool {
    let p = p.trim();
    if p.starts_with("\\\\?\\") {
        return p.to_ascii_uppercase().starts_with("\\\\?\\UNC\\");
    }
    if p.starts_with("\\\\") || p.starts_with("//") {
        return true;
    }
    let b = p.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        let radice = wide(&format!("{}:\\", b[0] as char));
        // 4 = DRIVE_REMOTE
        return unsafe { GetDriveTypeW(radice.as_ptr()) } == 4;
    }
    false
}

/// `\\server\condivisione\cartella` → ("server", "condivisione")
pub fn server_e_condivisione(p: &str) -> Option<(String, String)> {
    let p = p.trim().replace('/', "\\");
    let resto = p.strip_prefix("\\\\")?;
    let mut parti = resto.split('\\').filter(|s| !s.is_empty());
    let server = parti.next()?.to_string();
    let condivisione = parti.next().unwrap_or("").to_string();
    Some((server, condivisione))
}

// ---------------------------------------------------------------- collegamento

/// Collega `\\server\condivisione` con utente e password. Errori: «rete|host», «rete|credenziali»,
/// «rete|negato», «rete|altro|<codice>». Il codice 1219 (già collegato con un altro utente) non è un errore
/// per noi: se il percorso si apre lo stesso, va bene.
pub fn collega(server: &str, condivisione: &str, utente: &str, password: &str) -> Result<(), String> {
    let remoto = if condivisione.is_empty() {
        format!("\\\\{server}\\IPC$")
    } else {
        format!("\\\\{server}\\{condivisione}")
    };
    let mut remoto_w = wide(&remoto);
    let utente_w = wide(utente);
    let password_w = wide(password);
    let risorsa = NETRESOURCEW {
        dwScope: 0,
        dwType: RESOURCETYPE_DISK,
        dwDisplayType: 0,
        dwUsage: 0,
        lpLocalName: null_mut(),
        lpRemoteName: remoto_w.as_mut_ptr(),
        lpComment: null_mut(),
        lpProvider: null_mut(),
    };
    let codice = unsafe {
        WNetAddConnection2W(
            &risorsa,
            if password.is_empty() { null() } else { password_w.as_ptr() },
            if utente.is_empty() { null() } else { utente_w.as_ptr() },
            0,
        )
    };
    match codice {
        0 | 1219 | 85 => Ok(()),
        53 | 51 | 55 | 64 | 67 | 121 | 1203 | 1222 | 1231 => Err("rete|host".into()),
        86 | 1326 => Err("rete|credenziali".into()),
        5 => Err("rete|negato".into()),
        altro => Err(format!("rete|altro|{altro}")),
    }
}

/// Le connessioni salvate: [{server, condivisione, utente, password (cifrata)}]
fn connessioni_salvate() -> Vec<serde_json::Value> {
    let dati: serde_json::Value = serde_json::from_str(&crate::dati::leggi(&crate::dati::file_dati())).unwrap_or_default();
    dati.get("connessioni").and_then(|c| c.as_array()).cloned().unwrap_or_default()
}

/// Prima di una copia: se un percorso è `\\server\...` e per quel server c'è una connessione salvata,
/// la collega con le sue credenziali. Se non c'è, si usa quello che Windows ha già (unità collegate comprese).
pub fn collega_per(percorsi: &[&str]) -> Result<(), String> {
    let salvate = connessioni_salvate();
    for p in percorsi {
        let Some((server, condivisione)) = server_e_condivisione(p) else { continue };
        let Some(c) = salvate.iter().find(|c| {
            c.get("server")
                .and_then(|s| s.as_str())
                .map(|s| s.trim_start_matches('\\').eq_ignore_ascii_case(&server))
                .unwrap_or(false)
        }) else {
            continue;
        };
        let utente = c.get("utente").and_then(|s| s.as_str()).unwrap_or("");
        let cifrata = c.get("password").and_then(|s| s.as_str()).unwrap_or("");
        let password = decifra(cifrata)?;
        collega(&server, &condivisione, utente, &password)?;
    }
    Ok(())
}
