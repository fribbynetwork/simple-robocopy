// SPDX-License-Identifier: GPL-3.0-or-later
// In release niente finestra della console accanto all'app
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod aggiorna;
mod dati;
mod finestra;
mod pianifica;
mod prova;
mod rete;
mod robo;
mod svuota;
mod verifica;

use robo::{Attive, Contesto, Profilo, Riepilogo, Totali};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const PROGRAMMA: aggiorna::Programma = aggiorna::Programma {
    nome: "simple-robocopy",
    agente: "SimpleRobocopy",
    variabile: "SIMPLE_ROBOCOPY_CHECKLAST",
    repo: "fribbynetwork/simple-robocopy",
};

#[derive(Default)]
struct Stato {
    attive: Attive,
    /// I file copiati dall'ultima copia vera (percorsi di origine), per il controllo con hash
    ultimo_elenco: Mutex<Vec<robo::Copiato>>,
    annulla_hash: Arc<AtomicBool>,
    /// L'elenco fatto da «conta» per «cancella» (non si rielenca un NAS con decine di migliaia di file)
    cache_cancella: Mutex<Option<svuota::Elenco>>,
}

fn nome_processore() -> String {
    let out = Command::new("reg")
        .args(["query", "HKLM\\HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0", "/v", "ProcessorNameString"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output();
    if let Ok(o) = out {
        let t = String::from_utf8_lossy(&o.stdout).to_string();
        if let Some(riga) = t.lines().find(|l| l.contains("REG_SZ")) {
            if let Some((_, nome)) = riga.split_once("REG_SZ") {
                return nome.trim().split_whitespace().collect::<Vec<_>>().join(" ");
            }
        }
    }
    String::new()
}

/// Il Robocopy di questo Windows conosce /COMPRESS? (c'è solo da Windows 11 e Windows Server 2022)
fn conosce_compress() -> bool {
    Command::new("robocopy")
        .arg("/?")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_uppercase().contains("/COMPRESS"))
        .unwrap_or(false)
}

/// Il programma Robocopy c'è?
fn robocopy_presente() -> bool {
    Command::new("robocopy")
        .arg("/?")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .is_ok()
}

#[tauri::command(async)]
fn info_sistema(app: AppHandle) -> serde_json::Value {
    serde_json::json!({
        "versione": app.package_info().version.to_string(),
        "processore": nome_processore(),
        "logici": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        "compress": conosce_compress(),
        "robocopy": robocopy_presente(),
        "cartella": dati::cartella_dati().to_string_lossy(),
        "registri": dati::cartella_registri().to_string_lossy(),
    })
}

#[tauri::command]
fn leggi_dati() -> String {
    dati::leggi(&dati::file_dati())
}

#[tauri::command]
fn salva_dati(json: String) -> Result<(), String> {
    serde_json::from_str::<serde_json::Value>(&json).map_err(|_| "json".to_string())?;
    dati::scrivi(&dati::file_dati(), &json).map_err(|e| format!("io|{e}"))
}

#[tauri::command]
fn cifra_testo(testo: String) -> Result<String, String> {
    rete::cifra(&testo)
}

/// Prova il collegamento a un NAS con utente e password (in chiaro solo per questa chiamata, o quella cifrata già salvata)
#[tauri::command(async)]
fn prova_connessione(server: String, condivisione: String, utente: String, password: String, cifrata: String) -> Result<(), String> {
    let server = server.trim().trim_start_matches('\\').to_string();
    if server.is_empty() {
        return Err("rete|host".into());
    }
    let password = if password.is_empty() { rete::decifra(&cifrata)? } else { password };
    rete::collega(&server, condivisione.trim().trim_matches('\\'), utente.trim(), &password)?;
    // Se c'è una condivisione, deve anche potersi aprire
    if !condivisione.trim().is_empty() {
        let percorso = format!("\\\\{}\\{}", server, condivisione.trim().trim_matches('\\'));
        if std::fs::read_dir(&percorso).is_err() {
            return Err("rete|condivisione".into());
        }
    }
    Ok(())
}

#[tauri::command(async)]
fn thread_auto(profilo: Profilo) -> serde_json::Value {
    let a = robo::thread_automatici(&profilo);
    serde_json::json!({ "thread": a.thread, "logici": a.logici, "rete": a.rete, "rttMs": a.rtt_ms })
}

#[tauri::command(async)]
fn rc_comando(profilo: Profilo, prova: bool) -> String {
    let n = if profilo.thread == 0 { robo::thread_automatici(&profilo).thread } else { profilo.thread };
    robo::riga_comando(&profilo, prova, n)
}

#[tauri::command(async)]
fn rc_esegui(
    app: AppHandle,
    stato: State<Stato>,
    id: String,
    profilo: Profilo,
    prova: bool,
    totali: Option<Totali>,
) -> Result<Riepilogo, String> {
    let ctx = Contesto { app: Some(&app), attive: Some(stato.attive.clone()) };
    let (r, elenco) = robo::esegui(&ctx, &id, &profilo, prova, totali)?;
    if !prova {
        *stato.ultimo_elenco.lock().unwrap() = elenco;
    }
    Ok(r)
}

#[tauri::command]
fn rc_ferma(stato: State<Stato>, id: String) -> bool {
    stato.annulla_hash.store(true, Ordering::SeqCst);
    robo::ferma(&stato.attive, &id)
}

/// Controlla con hash i file dell'ultima copia
#[tauri::command(async)]
fn rc_hash(app: AppHandle, stato: State<Stato>, id: String) -> verifica::Esito {
    stato.annulla_hash.store(false, Ordering::SeqCst);
    let elenco = stato.ultimo_elenco.lock().unwrap().clone();
    verifica::controlla(&app, &id, &elenco, &stato.annulla_hash)
}

/// Test della destinazione: velocità di un file grande, di più file insieme e di tanti file piccoli
#[tauri::command(async)]
fn rc_test_destinazione(app: AppHandle, stato: State<Stato>, id: String, profilo: Profilo) -> Result<Vec<prova::Misura>, String> {
    prova::esegui(&app, &stato.attive, &id, &profilo)
}

/// «Cancella cartella veloce»: prima si conta (e si controlla il percorso) …
#[tauri::command(async)]
fn rc_cancella_conta(app: AppHandle, stato: State<Stato>, id: String, percorso: String) -> Result<svuota::Conteggio, String> {
    rete::collega_per(&[&percorso])?;
    let p = svuota::controlla(&percorso)?;
    let annulla = Arc::new(AtomicBool::new(false));
    stato.attive.lock().unwrap().insert(id.clone(), (0, annulla.clone()));
    let progresso = |file: usize, cartelle: usize| {
        let _ = app.emit("rc-cancella", serde_json::json!({ "id": id, "fase": "conteggio", "file": file, "cartelle": cartelle }));
    };
    let elenco = svuota::elenca(&p, &annulla, &progresso);
    stato.attive.lock().unwrap().remove(&id);
    let annullato = annulla.load(Ordering::SeqCst);
    let conteggio = svuota::Conteggio {
        file: elenco.file.len(),
        cartelle: elenco.cartelle.len(),
        collegamenti: elenco.collegamenti.len(),
        annullato,
    };
    *stato.cache_cancella.lock().unwrap() = if annullato { None } else { Some(elenco) };
    Ok(conteggio)
}

/// … poi si cancella, con molti thread insieme
#[tauri::command(async)]
fn rc_cancella(app: AppHandle, stato: State<Stato>, id: String, percorso: String) -> Result<svuota::Esito, String> {
    rete::collega_per(&[&percorso])?;
    let p = svuota::controlla(&percorso)?;
    let annulla = Arc::new(AtomicBool::new(false));
    stato.attive.lock().unwrap().insert(id.clone(), (0, annulla.clone()));
    let dalla_cache = stato.cache_cancella.lock().unwrap().take().filter(|e| e.radice == p);
    let elenco = match dalla_cache {
        Some(e) => e,
        None => {
            let conta = |file: usize, cartelle: usize| {
                let _ = app.emit("rc-cancella", serde_json::json!({ "id": id, "fase": "conteggio", "file": file, "cartelle": cartelle }));
            };
            svuota::elenca(&p, &annulla, &conta)
        }
    };
    let progresso = |fatti: usize, totale: usize| {
        let _ = app.emit("rc-cancella", serde_json::json!({ "id": id, "fase": "cancello", "fatti": fatti, "totale": totale }));
    };
    let esito = svuota::elimina(&elenco, svuota::thread_per(&percorso), &annulla, &progresso);
    stato.attive.lock().unwrap().remove(&id);
    Ok(esito)
}

#[tauri::command(async)]
fn pian_applica(profilo: Profilo) -> Result<(), String> {
    pianifica::applica(&profilo)
}

#[tauri::command(async)]
fn pian_stato(id: String) -> Option<String> {
    pianifica::prossima(&id)
}

#[tauri::command]
fn cronologia_leggi() -> String {
    dati::leggi(&dati::file_cronologia())
}

#[tauri::command]
fn cronologia_aggiungi(voce: serde_json::Value) {
    dati::cronologia_aggiungi(voce);
}

/// Apre un file o una cartella con il programma di Windows (il registro, la cartella dei registri)
#[tauri::command]
fn apri_percorso(percorso: String) -> Result<(), String> {
    let p = std::path::Path::new(&percorso);
    if !p.exists() {
        return Err("non_trovato".into());
    }
    Command::new("explorer")
        .arg(p)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("avvio|{e}"))
}

/// Controllo degli aggiornamenti: l'ultima versione su daticloud.it e se è più nuova di questa
#[tauri::command(async)]
fn aggiornamento_controlla(app: AppHandle) -> Result<serde_json::Value, String> {
    let attuale = app.package_info().version.to_string();
    let ultima = aggiorna::ultima_versione(&PROGRAMMA, &attuale)?;
    Ok(serde_json::json!({
        "attuale": attuale,
        "nuova": aggiorna::piu_nuova(&ultima, &attuale),
        "ultima": ultima,
    }))
}

/// Apre uno degli indirizzi del programma (pagina su daticloud.it, licenza, codice, fribbynetwork.net)
#[tauri::command]
fn apri_sito(chiave: String, lingua: String) -> Result<(), String> {
    let indirizzo = aggiorna::sito(&PROGRAMMA, &chiave, &lingua).ok_or_else(|| "sito".to_string())?;
    aggiorna::apri_pagina(&indirizzo)
}

/// Scelta di una cartella (la finestra di Windows)
#[tauri::command(async)]
fn scegli_cartella(app: AppHandle, iniziale: Option<String>) -> Option<String> {
    let mut d = app.dialog().file();
    if let Some(i) = iniziale {
        let p = std::path::PathBuf::from(i.trim());
        if p.is_dir() {
            d = d.set_directory(p);
        }
    }
    d.blocking_pick_folder().map(|p| p.to_string())
}

fn main() {
    // Copia pianificata: senza finestra
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--esegui") {
        let id = args.get(pos + 1).cloned().unwrap_or_default();
        std::process::exit(robo::senza_finestra(&id));
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Stato::default())
        .setup(|app| {
            // La finestra si crea qui per poter scegliere dove il motore web tiene i suoi file: accanto al programma
            let finestra = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::default())
                .title("Simple Robocopy")
                .inner_size(1500.0, 900.0)
                .min_inner_size(1000.0, 640.0)
                .center()
                .focused(true)
                .data_directory(dati::cartella_dati());
            finestra::apri(finestra, dati::cartella_dati())?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            info_sistema,
            leggi_dati,
            salva_dati,
            cifra_testo,
            prova_connessione,
            thread_auto,
            rc_comando,
            rc_esegui,
            rc_ferma,
            rc_hash,
            rc_test_destinazione,
            rc_cancella_conta,
            rc_cancella,
            pian_applica,
            pian_stato,
            cronologia_leggi,
            cronologia_aggiungi,
            apri_percorso,
            scegli_cartella,
            aggiornamento_controlla,
            apri_sito
        ])
        .on_window_event(|finestra, evento| {
            // Chiudendo la finestra si ferma anche la copia in corso
            if let WindowEvent::Destroyed = evento {
                let stato = finestra.app_handle().state::<Stato>();
                let ids: Vec<String> = stato.attive.lock().unwrap().keys().cloned().collect();
                for id in ids {
                    robo::ferma(&stato.attive, &id);
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("errore nell'avvio di Simple Robocopy");
}
