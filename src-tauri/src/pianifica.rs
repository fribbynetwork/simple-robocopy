// SPDX-License-Identifier: GPL-3.0-or-later
//! Copie pianificate con l'Utilità di pianificazione di Windows (`schtasks`).
//! L'attività lancia «SimpleRobocopy.exe --esegui <id>» con l'utente che l'ha creata, quando ha fatto l'accesso.

use crate::robo::Profilo;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn nome_attivita(id: &str) -> String {
    format!("SimpleRobocopy\\{id}")
}

fn schtasks(args: &[String]) -> Result<String, String> {
    let o = Command::new("schtasks")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("avvio|{e}"))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).to_string())
    } else {
        let t = String::from_utf8_lossy(&o.stderr).trim().to_string();
        let t = if t.is_empty() { String::from_utf8_lossy(&o.stdout).trim().to_string() } else { t };
        Err(format!("pian|{t}"))
    }
}

fn ora_valida(s: &str) -> bool {
    let p: Vec<&str> = s.split(':').collect();
    p.len() == 2
        && p[0].len() <= 2
        && p[1].len() == 2
        && p[0].parse::<u32>().map(|h| h < 24).unwrap_or(false)
        && p[1].parse::<u32>().map(|m| m < 60).unwrap_or(false)
}

/// Crea, cambia o toglie l'attività di un profilo secondo la sua pianificazione
pub fn applica(p: &Profilo) -> Result<(), String> {
    if p.id.is_empty() || !p.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("pian|id".into());
    }
    let nome = nome_attivita(&p.id);
    if !p.pianificazione.attiva {
        // Se non c'era non è un problema
        let _ = schtasks(&["/Delete".into(), "/TN".into(), nome, "/F".into()]);
        return Ok(());
    }
    let pi = &p.pianificazione;
    if !ora_valida(&pi.ora) {
        return Err("pian|ora".into());
    }
    let exe = std::env::current_exe().map_err(|e| format!("avvio|{e}"))?;
    let azione = format!("\"{}\" --esegui {}", exe.display(), p.id);
    let mut a: Vec<String> = vec!["/Create".into(), "/F".into(), "/TN".into(), nome, "/TR".into(), azione];
    match pi.frequenza.as_str() {
        "settimana" => {
            const OK: [&str; 7] = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
            let giorni: Vec<&str> = pi.giorni.iter().map(|s| s.as_str()).filter(|g| OK.contains(g)).collect();
            if giorni.is_empty() {
                return Err("pian|giorni".into());
            }
            a.extend(["/SC".into(), "WEEKLY".into(), "/D".into(), giorni.join(","), "/ST".into(), pi.ora.clone()]);
        }
        "mese" => {
            if !(1..=31).contains(&pi.giorno_mese) {
                return Err("pian|giorni".into());
            }
            a.extend(["/SC".into(), "MONTHLY".into(), "/D".into(), pi.giorno_mese.to_string(), "/ST".into(), pi.ora.clone()]);
        }
        "ore" => {
            if !(1..=23).contains(&pi.ogni_ore) {
                return Err("pian|ore".into());
            }
            a.extend(["/SC".into(), "HOURLY".into(), "/MO".into(), pi.ogni_ore.to_string(), "/ST".into(), pi.ora.clone()]);
        }
        _ => a.extend(["/SC".into(), "DAILY".into(), "/ST".into(), pi.ora.clone()]),
    }
    schtasks(&a).map(|_| ())
}

/// La prossima esecuzione, come la scrive Windows; None se l'attività non c'è
pub fn prossima(id: &str) -> Option<String> {
    let out = schtasks(&["/Query".into(), "/TN".into(), nome_attivita(id), "/FO".into(), "CSV".into(), "/NH".into()]).ok()?;
    let riga = out.lines().find(|l| !l.trim().is_empty())?;
    // "Nome attività","Prossima esecuzione","Stato"
    let campi: Vec<&str> = riga.split("\",\"").collect();
    if campi.len() >= 2 {
        Some(campi[1].trim_matches('"').to_string())
    } else {
        Some(String::new())
    }
}
