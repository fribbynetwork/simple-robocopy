// SPDX-License-Identifier: GPL-3.0-or-later
//! Controllo con hash (SHA-256) dei file appena copiati: ogni file si legge due volte, una dall'origine e
//! una dalla destinazione. Costa quanto rileggere ciò che si è copiato; i file già uguali non si toccano.

use crate::robo::Copiato;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Esito {
    pub totale: usize,
    pub fatti: usize,
    pub byte: u64,
    /// stessa dimensione ma contenuto diverso, o dimensioni diverse
    pub differenti: Vec<String>,
    /// non ci sono a destinazione
    pub mancanti: Vec<String>,
    /// non si sono potuti leggere
    pub errori: Vec<String>,
    pub annullato: bool,
}

fn hash_file(percorso: &PathBuf, annulla: &AtomicBool, contatore: &AtomicU64) -> std::io::Result<Option<[u8; 32]>> {
    let mut f = File::open(percorso)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if annulla.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        contatore.fetch_add(n as u64, Ordering::Relaxed);
    }
    Ok(Some(h.finalize().into()))
}

/// Il percorso di destinazione di un file di origine
fn destino(file: &str, origine: &str, destinazione: &str) -> Option<PathBuf> {
    let o = origine.trim_end_matches('\\');
    if file.len() <= o.len() || !file.to_lowercase().starts_with(&o.to_lowercase()) {
        return None;
    }
    let rel = file[o.len()..].trim_start_matches('\\');
    Some(PathBuf::from(destinazione.trim_end_matches('\\')).join(rel))
}

pub fn controlla(app: &AppHandle, id: &str, elenco: &[Copiato], annulla: &AtomicBool) -> Esito {
    let totale = elenco.len();
    let prossimo = AtomicUsize::new(0);
    let fatti = AtomicUsize::new(0);
    let byte = AtomicU64::new(0);
    let risultato: Mutex<Esito> = Mutex::new(Esito { totale, ..Default::default() });
    let lavoratori = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);

    std::thread::scope(|s| {
        for _ in 0..lavoratori {
            s.spawn(|| loop {
                if annulla.load(Ordering::Relaxed) {
                    break;
                }
                let i = prossimo.fetch_add(1, Ordering::Relaxed);
                if i >= totale {
                    break;
                }
                let voce = &elenco[i];
                let file = &voce.file;
                let src = PathBuf::from(file);
                let Some(dst) = destino(file, &voce.da, &voce.a) else {
                    risultato.lock().unwrap().errori.push(file.clone());
                    fatti.fetch_add(1, Ordering::Relaxed);
                    continue;
                };
                let (ms, md) = (std::fs::metadata(&src), std::fs::metadata(&dst));
                match (ms, md) {
                    (Ok(a), Ok(b)) => {
                        if a.len() != b.len() {
                            risultato.lock().unwrap().differenti.push(dst.to_string_lossy().into_owned());
                        } else {
                            match (hash_file(&src, annulla, &byte), hash_file(&dst, annulla, &byte)) {
                                (Ok(Some(x)), Ok(Some(y))) => {
                                    if x != y {
                                        risultato.lock().unwrap().differenti.push(dst.to_string_lossy().into_owned());
                                    }
                                }
                                (Ok(None), _) | (_, Ok(None)) => break,
                                _ => risultato.lock().unwrap().errori.push(file.clone()),
                            }
                        }
                    }
                    (Ok(_), Err(_)) => risultato.lock().unwrap().mancanti.push(dst.to_string_lossy().into_owned()),
                    // il file d'origine è sparito o è stato cambiato mentre si copiava: non è un errore della copia
                    (Err(_), _) => risultato.lock().unwrap().errori.push(file.clone()),
                }
                fatti.fetch_add(1, Ordering::Relaxed);
            });
        }
        // Intanto si avvisa l'interfaccia dell'avanzamento
        loop {
            let f = fatti.load(Ordering::Relaxed);
            let _ = app.emit(
                "rc-verifica",
                serde_json::json!({ "id": id, "fatti": f, "totale": totale, "byte": byte.load(Ordering::Relaxed) }),
            );
            if f >= totale || annulla.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    });

    let mut e = risultato.into_inner().unwrap();
    e.fatti = fatti.load(Ordering::Relaxed);
    e.byte = byte.load(Ordering::Relaxed);
    e.annullato = annulla.load(Ordering::Relaxed);
    e
}
