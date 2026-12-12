// SPDX-License-Identifier: GPL-3.0-or-later
//! Test della destinazione: copia con Robocopy alcuni file di prova (un file grande da solo, più file grandi
//! insieme, tanti file piccoli con thread diversi) e misura quanto ci mette. Serve a capire dove sta il limite:
//! nella velocità di un singolo flusso di rete, nell'attesa per ogni file o nel NAS. I file di prova stanno in
//! una cartella temporanea della destinazione e si cancellano alla fine, anche se il test viene fermato.

use crate::robo::{normalizza, per_fs, per_robocopy, thread_automatici, Attive, Profilo};
use crate::{dati, rete};
use serde::Serialize;
use std::fs::File;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MB: u64 = 1_048_576;
const GRANDE_MB: u64 = 96;
const GRANDI_N: u64 = 4;
const GRANDI_MB: u64 = 48;
/// File piccoli: 300 per la prova a un thread (a un thread sono lenti), 600 per quelle con più thread
/// (con 128 thread 300 file non basterebbero a mandarli tutti a regime)
const PICCOLI1_N: u64 = 300;
const PICCOLI_N: u64 = 600;
const PICCOLI_KB: u64 = 16;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Misura {
    /// «grande1», «grandi4», «piccoli1», «piccoliN», «piccoli64»
    pub codice: String,
    pub file: u64,
    pub byte: u64,
    pub secondi: f64,
    pub thread: u32,
}

/// Scrive un file di byte pseudo-casuali (non comprimibili: i NAS con compressione o deduplicazione
/// falserebbero la misura con file di zeri)
fn scrivi_casuale(percorso: &Path, byte: u64, seme: u64) -> std::io::Result<()> {
    let mut f = File::create(percorso)?;
    let mut s = seme.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut buf = vec![0u8; 1 << 20];
    let mut resto = byte;
    while resto > 0 {
        let n = resto.min(buf.len() as u64) as usize;
        for pezzo in buf[..n].chunks_mut(8) {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let b = s.to_le_bytes();
            pezzo.copy_from_slice(&b[..pezzo.len()]);
        }
        f.write_all(&buf[..n])?;
        resto -= n as u64;
    }
    Ok(())
}

fn genera(locale: &Path) -> Result<(), String> {
    let io = |e: std::io::Error| format!("io|{e}");
    for d in ["g", "q", "p1", "p"] {
        std::fs::create_dir_all(locale.join(d)).map_err(io)?;
    }
    scrivi_casuale(&locale.join("g").join("grande.bin"), GRANDE_MB * MB, 1).map_err(io)?;
    for i in 0..GRANDI_N {
        scrivi_casuale(&locale.join("q").join(format!("grande{i}.bin")), GRANDI_MB * MB, 10 + i).map_err(io)?;
    }
    for i in 0..PICCOLI_N {
        let nome = format!("piccolo{i:04}.bin");
        scrivi_casuale(&locale.join("p").join(&nome), PICCOLI_KB * 1024, 100 + i).map_err(io)?;
        if i < PICCOLI1_N {
            std::fs::copy(locale.join("p").join(&nome), locale.join("p1").join(&nome)).map_err(io)?;
        }
    }
    Ok(())
}

/// Cancella una cartella creata dal test (con qualche tentativo: sul NAS i file si liberano con un po' di ritardo)
fn cancella(percorso: &Path) {
    for _ in 0..4 {
        if !percorso.exists() || std::fs::remove_dir_all(percorso).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

/// Cancella la cartella di prova con più thread (lo stesso motore di «Cancella cartella veloce»): sul NAS ogni
/// cancellazione costa un'attesa, e una dopo l'altra migliaia di file piccoli richiedono minuti.
fn cancella_veloce(app: &AppHandle, id: &str, radice: &Path) {
    if !radice.exists() {
        return;
    }
    let mai = AtomicBool::new(false);
    let elenco = crate::svuota::elenca(radice, &mai, &|_, _| {});
    let progresso = |fatti: usize, totale: usize| {
        let _ = app.emit("rc-test", serde_json::json!({ "id": id, "fase": "pulizia", "fatti": fatti, "totale": totale }));
    };
    crate::svuota::elimina(&elenco, 32, &mai, &progresso);
    // se resta qualcosa il vecchio metodo ci riprova
    cancella(radice);
}

pub fn esegui(app: &AppHandle, attive: &Attive, id: &str, p: &Profilo) -> Result<Vec<Misura>, String> {
    let dest = normalizza(&p.destinazione);
    if dest.is_empty() {
        return Err("destinazione_vuota".into());
    }
    rete::collega_per(&[&p.destinazione])?;
    let radice = per_fs(&dest);
    std::fs::create_dir_all(&radice).map_err(|e| format!("io|{e}"))?;
    let (marca, _) = dati::adesso();
    let cartella_test = radice.join(format!(".simple-robocopy-prova-{marca}"));
    let locale = std::env::temp_dir().join(format!("sr-prova-{marca}"));

    let annulla = Arc::new(AtomicBool::new(false));
    attive.lock().unwrap().insert(id.to_string(), (0, annulla.clone()));
    let risultato = lavora(app, attive, id, p, &locale, &cartella_test, &annulla);
    attive.lock().unwrap().remove(id);
    // sempre, anche dopo un errore o uno Stop
    cancella_veloce(app, id, &cartella_test);
    cancella(&locale);
    risultato
}

fn lavora(
    app: &AppHandle,
    attive: &Attive,
    id: &str,
    p: &Profilo,
    locale: &Path,
    cartella_test: &PathBuf,
    annulla: &Arc<AtomicBool>,
) -> Result<Vec<Misura>, String> {
    let emetti = |v: serde_json::Value| {
        let _ = app.emit("rc-test", v);
    };
    emetti(serde_json::json!({ "id": id, "fase": "preparo" }));
    genera(locale)?;

    let n = if p.thread == 0 { thread_automatici(p).thread } else { p.thread };
    // (codice, cartella locale, sottocartella nella destinazione, thread, file, byte)
    let byte1 = PICCOLI1_N * PICCOLI_KB * 1024;
    let byte_n = PICCOLI_N * PICCOLI_KB * 1024;
    let mut piano: Vec<(&str, &str, &str, u32, u64, u64)> = vec![
        ("grande1", "g", "g", 1, 1, GRANDE_MB * MB),
        ("grandi4", "q", "q", 4, GRANDI_N, GRANDI_N * GRANDI_MB * MB),
        ("piccoli1", "p1", "p1", 1, PICCOLI1_N, byte1),
    ];
    if n > 1 {
        piano.push(("piccoliN", "p", "pn", n, PICCOLI_N, byte_n));
    }
    for alto in [64u32, 128] {
        if n != alto {
            piano.push((if alto == 64 { "piccoli64" } else { "piccoli128" }, "p", if alto == 64 { "p64" } else { "p128" }, alto, PICCOLI_N, byte_n));
        }
    }
    let totale = piano.len();
    let mut misure: Vec<Misura> = Vec::new();

    for (indice, (codice, sorgente, sotto, thread, file, byte)) in piano.into_iter().enumerate() {
        if annulla.load(Ordering::SeqCst) {
            break;
        }
        emetti(serde_json::json!({ "id": id, "fase": "avvio", "codice": codice, "thread": thread, "file": file, "indice": indice, "totale": totale }));
        let origine = locale.join(sorgente);
        let destinazione = cartella_test.join(sotto);
        let mut cmd = Command::new("robocopy");
        cmd.raw_arg(per_robocopy(&origine.to_string_lossy())).raw_arg(per_robocopy(&destinazione.to_string_lossy()));
        cmd.args(["/E", &format!("/MT:{thread}"), "/R:1", "/W:1", "/NP", "/NFL", "/NDL", "/NJH", "/NJS"]);
        // le opzioni del profilo che cambiano la velocità, per misurare ciò che userà la copia vera
        if p.compressione {
            cmd.arg("/COMPRESS");
        }
        if p.non_bufferizzato {
            cmd.arg("/J");
        }
        if p.riprendibile {
            cmd.arg("/Z");
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
        let inizio = Instant::now();
        let mut figlio = cmd.spawn().map_err(|e| format!("avvio|{e}"))?;
        attive.lock().unwrap().insert(id.to_string(), (figlio.id(), annulla.clone()));
        let codice_uscita = loop {
            match figlio.try_wait() {
                Ok(Some(s)) => break s.code().unwrap_or(-1),
                Ok(None) => std::thread::sleep(Duration::from_millis(80)),
                Err(_) => break -1,
            }
        };
        let secondi = inizio.elapsed().as_secs_f64();
        attive.lock().unwrap().insert(id.to_string(), (0, annulla.clone()));
        if annulla.load(Ordering::SeqCst) {
            break;
        }
        if !(0..8).contains(&codice_uscita) {
            return Err(format!("test|{codice_uscita}"));
        }
        let m = Misura { codice: codice.to_string(), file, byte, secondi, thread };
        emetti(serde_json::json!({ "id": id, "fase": "fatto", "misura": m, "indice": indice, "totale": totale }));
        misure.push(m);
    }
    Ok(misure)
}
