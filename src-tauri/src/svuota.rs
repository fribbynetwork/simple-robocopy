// SPDX-License-Identifier: GPL-3.0-or-later
//! «Cancella cartella veloce»: cancella una cartella con tutto il suo contenuto usando molti thread insieme.
//! Su un NAS ogni cancellazione costa un'attesa di rete: una dopo l'altra (come fa Esplora risorse, o Robocopy
//! con /MIR, che non cancella in parallelo) migliaia di file richiedono minuti; con 32-64 insieme molto meno.
//! Non passa dal Cestino. I collegamenti (symlink e giunzioni) si tolgono senza seguirli.

use crate::robo::{e_radice_condivisione, e_radice_unita, normalizza, per_fs};
use crate::rete;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Ciò che c'è da cancellare, elencato una volta sola
#[derive(Clone, Default)]
pub struct Elenco {
    pub radice: PathBuf,
    pub file: Vec<PathBuf>,
    /// symlink e giunzioni: si tolgono, non si seguono
    pub collegamenti: Vec<PathBuf>,
    /// la radice compresa; a ogni profondità in fondo si cancellano per ultime
    pub cartelle: Vec<PathBuf>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Conteggio {
    pub file: usize,
    pub cartelle: usize,
    pub collegamenti: usize,
    pub annullato: bool,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Esito {
    pub totale: usize,
    pub cancellati: usize,
    pub falliti: usize,
    /// i primi che non si sono potuti cancellare (file in uso, accesso negato…)
    pub esempi: Vec<String>,
    pub secondi: f64,
    pub annullato: bool,
}

/// Cartelle di sistema che non si cancellano mai con questo strumento (neanche le loro sottocartelle), su ogni disco
const PROTETTE: [&str; 5] = ["windows", "program files", "program files (x86)", "programdata", "system volume information"];

/// Il percorso senza il disco o la condivisione amministrativa: «C:\Users\mario\x» e «\\pc\c$\Users\mario\x»
/// diventano entrambi «users\mario\x». Per le altre condivisioni di rete non c'è niente da controllare qui.
fn dopo_il_disco(minuscolo: &str) -> Result<Option<String>, String> {
    if let Some(resto) = minuscolo.strip_prefix("\\\\") {
        let parti: Vec<&str> = resto.split('\\').filter(|s| !s.is_empty()).collect();
        if parti.len() < 2 {
            return Err("cancella_radice".into());
        }
        let amministrativa = parti[1].len() == 2 && parti[1].ends_with('$') && parti[1].as_bytes()[0].is_ascii_alphabetic();
        return Ok(if amministrativa { Some(parti[2..].join("\\")) } else { None });
    }
    let b = minuscolo.as_bytes();
    if b.len() < 3 || b[1] != b':' || b[2] != b'\\' {
        return Err("cancella_percorso".into());
    }
    Ok(Some(minuscolo[3..].to_string()))
}

/// Controlli prima di cancellare. Gli errori sono codici che l'interfaccia traduce.
pub fn controlla(percorso: &str) -> Result<PathBuf, String> {
    let n = normalizza(percorso);
    if n.is_empty() {
        return Err("cancella_vuoto".into());
    }
    let minuscolo = n.to_lowercase();
    // i percorsi «\\?\…» saltano i controlli di Windows: non li accetto
    if minuscolo.starts_with("\\\\?\\") || minuscolo.starts_with("\\\\.\\") {
        return Err("cancella_percorso".into());
    }
    // radici: un disco, una condivisione di rete intera o un server
    if e_radice_unita(&n) || e_radice_condivisione(&n) {
        return Err("cancella_radice".into());
    }
    if let Some(dopo) = dopo_il_disco(&minuscolo)? {
        let componenti: Vec<&str> = dopo.split('\\').filter(|s| !s.is_empty()).collect();
        let primo = componenti.first().copied().unwrap_or("");
        let di_sistema = PROTETTE.contains(&primo) || primo.starts_with('$');
        // «Users» e «Users\nome» (il profilo di un utente): sì invece le cartelle più in basso
        let profili = (primo == "users" || primo == "utenti") && componenti.len() <= 2;
        if di_sistema || profili {
            return Err("cancella_sistema".into());
        }
    }
    // il profilo dell'utente e le cartelle che lo contengono, il programma stesso e i suoi dati
    let sopra = |protetto: &Path| {
        let p = protetto.to_string_lossy().to_lowercase();
        let p = p.trim_end_matches('\\');
        minuscolo == p || p.starts_with(&format!("{}\\", minuscolo))
    };
    if let Ok(profilo) = std::env::var("USERPROFILE") {
        if sopra(Path::new(&profilo)) {
            return Err("cancella_sistema".into());
        }
    }
    if sopra(&crate::dati::cartella_eseguibile()) || sopra(&crate::dati::cartella_dati()) {
        return Err("cancella_programma".into());
    }
    let p = per_fs(&n);
    let meta = std::fs::symlink_metadata(&p).map_err(|_| "cancella_manca".to_string())?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err("cancella_non_cartella".into());
    }
    Ok(p)
}

/// Elenca tutto ciò che c'è sotto la radice. `progresso(file, cartelle)` ogni tanto.
pub fn elenca(radice: &Path, annulla: &AtomicBool, progresso: &dyn Fn(usize, usize)) -> Elenco {
    let mut e = Elenco { radice: radice.to_path_buf(), ..Default::default() };
    e.cartelle.push(radice.to_path_buf());
    let mut da_vedere: Vec<PathBuf> = vec![radice.to_path_buf()];
    let mut visti = 0usize;
    let mut ultimo = Instant::now();
    while let Some(c) = da_vedere.pop() {
        if annulla.load(Ordering::Relaxed) {
            break;
        }
        let Ok(voci) = std::fs::read_dir(&c) else { continue };
        for v in voci.flatten() {
            let p = v.path();
            match v.file_type() {
                Ok(t) if t.is_symlink() => e.collegamenti.push(p),
                Ok(t) if t.is_dir() => {
                    e.cartelle.push(p.clone());
                    da_vedere.push(p);
                }
                _ => e.file.push(p),
            }
            visti += 1;
            if visti % 500 == 0 && ultimo.elapsed() >= Duration::from_millis(300) {
                progresso(e.file.len() + e.collegamenti.len(), e.cartelle.len());
                ultimo = Instant::now();
            }
        }
    }
    progresso(e.file.len() + e.collegamenti.len(), e.cartelle.len());
    e
}

/// Toglie un file (anche se è di sola lettura) o un collegamento; una cartella si toglie solo se è vuota
fn togli(p: &Path, cartella: bool) -> bool {
    let prova = |p: &Path| -> std::io::Result<()> {
        if cartella {
            std::fs::remove_dir(p)
        } else {
            match std::fs::remove_file(p) {
                Ok(()) => Ok(()),
                // collegamento a una cartella (giunzione o symlink): si toglie come cartella, senza toccare ciò a cui punta
                Err(_) => std::fs::remove_dir(p),
            }
        }
    };
    if prova(p).is_ok() {
        return true;
    }
    // sola lettura: si toglie l'attributo e si riprova
    if let Ok(meta) = std::fs::symlink_metadata(p) {
        let mut perm = meta.permissions();
        if perm.readonly() {
            perm.set_readonly(false);
            let _ = std::fs::set_permissions(p, perm);
        }
    }
    if prova(p).is_ok() {
        return true;
    }
    // un'attesa e un ultimo tentativo: sul NAS i file si liberano con un po' di ritardo
    std::thread::sleep(Duration::from_millis(250));
    prova(p).is_ok()
}

/// Una serie di elementi indipendenti, cancellati da `thread` thread insieme
fn in_parallelo(
    elementi: &[PathBuf],
    cartelle: bool,
    thread: usize,
    annulla: &AtomicBool,
    fatti: &AtomicUsize,
    falliti: &AtomicUsize,
    esempi: &Mutex<Vec<String>>,
) {
    let prossimo = AtomicUsize::new(0);
    let lavoratori = thread.clamp(1, 128).min(elementi.len().max(1));
    std::thread::scope(|s| {
        for _ in 0..lavoratori {
            s.spawn(|| loop {
                if annulla.load(Ordering::Relaxed) {
                    break;
                }
                let i = prossimo.fetch_add(1, Ordering::Relaxed);
                if i >= elementi.len() {
                    break;
                }
                if !togli(&elementi[i], cartelle) {
                    falliti.fetch_add(1, Ordering::Relaxed);
                    let mut v = esempi.lock().unwrap();
                    if v.len() < 30 {
                        v.push(elementi[i].to_string_lossy().to_string());
                    }
                }
                fatti.fetch_add(1, Ordering::Relaxed);
            });
        }
    });
}

/// Cancella tutto ciò che è nell'elenco: prima file e collegamenti, poi le cartelle dalle più profonde.
/// `progresso(fatti, totale)` ogni tanto (da un thread a parte, mentre si lavora).
pub fn elimina(elenco: &Elenco, thread: usize, annulla: &AtomicBool, progresso: &(dyn Fn(usize, usize) + Sync)) -> Esito {
    let inizio = Instant::now();
    let totale = elenco.file.len() + elenco.collegamenti.len() + elenco.cartelle.len();
    let fatti = AtomicUsize::new(0);
    let falliti = AtomicUsize::new(0);
    let esempi: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let finito = AtomicBool::new(false);

    // le cartelle per profondità: quelle allo stesso livello sono indipendenti e si tolgono insieme
    let profondita = |p: &PathBuf| p.components().count();
    let mut cartelle = elenco.cartelle.clone();
    cartelle.sort_by_key(|p| std::cmp::Reverse(profondita(p)));

    std::thread::scope(|s| {
        s.spawn(|| {
            while !finito.load(Ordering::Relaxed) {
                progresso(fatti.load(Ordering::Relaxed), totale);
                std::thread::sleep(Duration::from_millis(400));
            }
        });
        in_parallelo(&elenco.file, false, thread, annulla, &fatti, &falliti, &esempi);
        in_parallelo(&elenco.collegamenti, false, thread, annulla, &fatti, &falliti, &esempi);
        let mut i = 0;
        while i < cartelle.len() && !annulla.load(Ordering::Relaxed) {
            let livello = profondita(&cartelle[i]);
            let mut j = i;
            while j < cartelle.len() && profondita(&cartelle[j]) == livello {
                j += 1;
            }
            in_parallelo(&cartelle[i..j], true, thread, annulla, &fatti, &falliti, &esempi);
            i = j;
        }
        finito.store(true, Ordering::Relaxed);
    });
    let f = fatti.load(Ordering::Relaxed);
    progresso(f, totale);
    Esito {
        totale,
        cancellati: f.saturating_sub(falliti.load(Ordering::Relaxed)),
        falliti: falliti.load(Ordering::Relaxed),
        esempi: esempi.into_inner().unwrap(),
        secondi: inizio.elapsed().as_secs_f64(),
        annullato: annulla.load(Ordering::Relaxed),
    }
}

/// Quanti thread: verso la rete servono molti, fra dischi locali pochi
pub fn thread_per(percorso: &str) -> usize {
    if rete::percorso_di_rete(percorso) {
        64
    } else {
        16
    }
}
