// SPDX-License-Identifier: GPL-3.0-or-later
//! Costruzione della riga di Robocopy, esecuzione e lettura del registro mentre la copia procede.

use crate::{dati, rete};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Le copie in corso: numero del processo (per fermarlo) e segnale di «fermata richiesta»
pub type Attive = Arc<Mutex<HashMap<String, (u32, Arc<AtomicBool>)>>>;

// ---------------------------------------------------------------- il profilo

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Pianificazione {
    pub attiva: bool,
    /// «giorno», «settimana», «mese», «ore»
    pub frequenza: String,
    pub ora: String,
    /// MON, TUE, WED, THU, FRI, SAT, SUN
    pub giorni: Vec<String>,
    pub giorno_mese: u32,
    pub ogni_ore: u32,
}

impl Default for Pianificazione {
    fn default() -> Self {
        Pianificazione {
            attiva: false,
            frequenza: "giorno".into(),
            ora: "02:00".into(),
            giorni: vec!["MON".into()],
            giorno_mese: 1,
            ogni_ore: 6,
        }
    }
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Profilo {
    pub id: String,
    pub nome: String,
    pub origine: String,
    pub destinazione: String,
    /// «copia» (/E), «senzaVuote» (/S), «specchio» (/MIR), «sposta» (/E /MOVE)
    pub modo: String,
    /// 0 = scelti dal programma in base al processore
    pub thread: u32,
    pub tentativi: u32,
    pub attesa: u32,
    pub riprendibile: bool,
    pub non_bufferizzato: bool,
    pub fft: bool,
    pub compressione: bool,
    pub salta_giunzioni: bool,
    /// attributi copiati: DAT, DATS, DATSOU
    pub copia: String,
    pub dcopy: String,
    pub solo_piu_nuovi: bool,
    /// uno per riga
    pub escludi_cartelle: String,
    pub escludi_file: String,
    pub eta_min: String,
    pub eta_max: String,
    /// in MB
    pub dim_min: String,
    pub dim_max: String,
    /// pausa fra un blocco e l'altro, in millisecondi (/IPG)
    pub banda: u32,
    pub extra: String,
    pub conta_prima: bool,
    /// «no», «veloce», «hash»
    pub verifica: String,
    pub pianificazione: Pianificazione,
}

impl Default for Profilo {
    fn default() -> Self {
        Profilo {
            id: String::new(),
            nome: String::new(),
            origine: String::new(),
            destinazione: String::new(),
            modo: "copia".into(),
            thread: 0,
            tentativi: 2,
            attesa: 2,
            riprendibile: false,
            non_bufferizzato: false,
            fft: false,
            compressione: false,
            salta_giunzioni: true,
            copia: "DAT".into(),
            dcopy: "DAT".into(),
            solo_piu_nuovi: false,
            escludi_cartelle: String::new(),
            escludi_file: String::new(),
            eta_min: String::new(),
            eta_max: String::new(),
            dim_min: String::new(),
            dim_max: String::new(),
            banda: 0,
            extra: String::new(),
            conta_prima: true,
            verifica: "no".into(),
            pianificazione: Pianificazione::default(),
        }
    }
}

// ---------------------------------------------------------------- thread in base al processore

pub struct AutoThread {
    pub thread: u32,
    pub logici: u32,
    /// un percorso è di rete
    pub rete: bool,
    /// tempo di risposta del NAS (millisecondi), se si è potuto misurare
    pub rtt_ms: Option<u32>,
}

/// Quanto ci mette il server a rispondere: il tempo di una connessione alla porta 445 (SMB), il migliore di tre
/// prove. Si ricorda per due minuti, perché l'interfaccia lo chiede a ogni modifica del modulo.
fn rtt_server(percorso: &str) -> Option<u32> {
    use std::net::{TcpStream, ToSocketAddrs};
    use std::sync::OnceLock;
    static MEMORIA: OnceLock<Mutex<HashMap<String, (Instant, Option<u32>)>>> = OnceLock::new();
    let (server, _) = rete::server_e_condivisione(percorso)?;
    let chiave = server.to_lowercase();
    let memoria = MEMORIA.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some((quando, v)) = memoria.lock().unwrap().get(&chiave) {
        if quando.elapsed() < Duration::from_secs(120) {
            return *v;
        }
    }
    let indirizzo = format!("{server}:445").to_socket_addrs().ok().and_then(|mut i| i.next());
    let misura = indirizzo.and_then(|a| {
        (0..3)
            .filter_map(|_| {
                let t = Instant::now();
                TcpStream::connect_timeout(&a, Duration::from_millis(800)).ok().map(|_| t.elapsed())
            })
            .min()
            .map(|d| (d.as_secs_f64() * 1000.0).round() as u32)
    });
    memoria.lock().unwrap().insert(chiave, (Instant::now(), misura));
    misura
}

/// Thread scelti dal programma in base al processore e al tipo di destinazione.
/// Verso un NAS i thread aspettano soprattutto la rete: quanti i processori, fra 8 e 16. Se il NAS risponde
/// lentamente (un collegamento VPN, per esempio) servono più file insieme per tenere occupato il collegamento:
/// 32 da 4 ms in su, 64 da 15 ms. Fra dischi locali di più si fa poco: la metà dei processori, fra 4 e 8.
pub fn thread_automatici(p: &Profilo) -> AutoThread {
    let logici = std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(4);
    let rete = rete::percorso_di_rete(&p.origine) || rete::percorso_di_rete(&p.destinazione);
    let rtt_ms = if rete { rtt_server(&p.origine).or_else(|| rtt_server(&p.destinazione)) } else { None };
    let thread = if rete {
        let base = logici.clamp(8, 16);
        match rtt_ms {
            Some(r) if r >= 15 => 64,
            Some(r) if r >= 4 => base.max(32),
            _ => base,
        }
    } else {
        (logici / 2).clamp(4, 8)
    };
    AutoThread { thread, logici, rete, rtt_ms }
}

// ---------------------------------------------------------------- percorsi

/// Senza spazi e barre inutili. L'unica barra finale che resta è nella radice di un'unità («D:\»).
pub fn normalizza(p: &str) -> String {
    let mut s = p.trim().replace('/', "\\");
    while s.len() > 2 && s.ends_with('\\') && !s.ends_with(":\\") {
        s.pop();
    }
    if s.len() == 3 && s.ends_with(":\\") {
        s.pop();
    }
    s
}

pub fn e_radice_unita(n: &str) -> bool {
    n.len() == 2 && n.as_bytes()[1] == b':'
}

pub fn e_radice_condivisione(n: &str) -> bool {
    match rete::server_e_condivisione(n) {
        Some((_, c)) => !c.is_empty() && n.trim_start_matches('\\').split('\\').filter(|s| !s.is_empty()).count() == 2,
        None => false,
    }
}

pub fn per_fs(n: &str) -> PathBuf {
    if e_radice_unita(n) {
        PathBuf::from(format!("{n}\\"))
    } else {
        PathBuf::from(n)
    }
}

/// Il percorso come si passa a Robocopy: fra virgolette, con la barra doppia dopo «D:» (altrimenti
/// Robocopy legge `\"` come una virgoletta da conservare)
pub fn per_robocopy(n: &str) -> String {
    if e_radice_unita(n) {
        format!("\"{n}\\\\\"")
    } else {
        format!("\"{n}\"")
    }
}

/// Controlli prima di partire. Gli errori sono codici che l'interfaccia traduce.
pub fn controlla(p: &Profilo) -> Result<(), String> {
    let o = normalizza(&p.origine);
    let d = normalizza(&p.destinazione);
    if o.is_empty() {
        return Err("origine_vuota".into());
    }
    if d.is_empty() {
        return Err("destinazione_vuota".into());
    }
    let (ol, dl) = (o.to_lowercase(), d.to_lowercase());
    if ol == dl {
        return Err("percorsi_uguali".into());
    }
    if dl.starts_with(&format!("{}\\", ol.trim_end_matches('\\'))) {
        return Err("destinazione_dentro_origine".into());
    }
    // Con specchio, sposta e sincronizza si scrive anche nell'origine o la si cancella: l'origine non può stare
    // dentro la destinazione
    let distruttivo = p.modo == "specchio" || p.modo == "sposta" || p.modo == "sincronizza";
    if distruttivo && ol.starts_with(&format!("{}\\", dl.trim_end_matches('\\'))) {
        return Err("origine_dentro_destinazione".into());
    }
    if p.modo == "specchio" && (e_radice_unita(&d) || e_radice_condivisione(&d)) {
        return Err("specchio_radice".into());
    }
    Ok(())
}

// ---------------------------------------------------------------- la riga di comando

fn righe(testo: &str) -> Vec<String> {
    testo.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

fn solo_cifre(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// Divide una riga in parole; le virgolette tengono insieme gli spazi
fn parole(testo: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut cur = String::new();
    let mut dentro = false;
    let mut c_e = false;
    for c in testo.chars() {
        match c {
            '"' => {
                dentro = !dentro;
                c_e = true;
            }
            c if c.is_whitespace() && !dentro => {
                if c_e || !cur.is_empty() {
                    v.push(std::mem::take(&mut cur));
                    c_e = false;
                }
            }
            c => cur.push(c),
        }
    }
    if c_e || !cur.is_empty() {
        v.push(cur);
    }
    v
}

/// Gli argomenti che il profilo sceglie (senza i percorsi e senza quelli che servono solo a leggere il registro)
pub fn argomenti(p: &Profilo, prova: bool, thread: u32) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    match p.modo.as_str() {
        "specchio" => a.push("/MIR".into()),
        "senzaVuote" => a.push("/S".into()),
        // Sincronizza: si copia in un verso e poi nell'altro, ogni volta solo ciò che è nuovo o più recente
        "sincronizza" => {
            a.push("/E".into());
            a.push("/XO".into());
        }
        "sposta" => {
            a.push("/E".into());
            a.push("/MOVE".into());
        }
        _ => a.push("/E".into()),
    }
    // Robocopy non accetta /IPG (limite di banda) insieme a /MT: con il limite si copia un file alla volta
    if p.banda == 0 {
        a.push(format!("/MT:{}", thread.clamp(1, 128)));
    }
    a.push(format!("/R:{}", p.tentativi.min(1000)));
    a.push(format!("/W:{}", p.attesa.min(3600)));
    if p.riprendibile {
        a.push("/Z".into());
    }
    if p.non_bufferizzato {
        a.push("/J".into());
    }
    if p.fft {
        a.push("/FFT".into());
    }
    if p.compressione {
        a.push("/COMPRESS".into());
    }
    if p.salta_giunzioni {
        a.push("/XJ".into());
    }
    let ok_attr = |s: &str| !s.is_empty() && s.chars().all(|c| "DATSOUP".contains(c));
    if ok_attr(&p.copia) {
        a.push(format!("/COPY:{}", p.copia));
    }
    if ok_attr(&p.dcopy) {
        a.push(format!("/DCOPY:{}", p.dcopy));
    }
    if p.solo_piu_nuovi && p.modo != "sincronizza" {
        a.push("/XO".into());
    }
    if let Some(n) = solo_cifre(&p.eta_min) {
        a.push(format!("/MINAGE:{n}"));
    }
    if let Some(n) = solo_cifre(&p.eta_max) {
        a.push(format!("/MAXAGE:{n}"));
    }
    if let Some(n) = solo_cifre(&p.dim_min) {
        a.push(format!("/MIN:{}", n.saturating_mul(1_048_576)));
    }
    if let Some(n) = solo_cifre(&p.dim_max) {
        a.push(format!("/MAX:{}", n.saturating_mul(1_048_576)));
    }
    if p.banda > 0 {
        a.push(format!("/IPG:{}", p.banda.min(10_000)));
    }
    if prova {
        a.push("/L".into());
    }
    let cartelle = righe(&p.escludi_cartelle);
    if !cartelle.is_empty() {
        a.push("/XD".into());
        a.extend(cartelle);
    }
    let file = righe(&p.escludi_file);
    if !file.is_empty() {
        a.push("/XF".into());
        a.extend(file);
    }
    a.extend(parole(&p.extra));
    a
}

/// La riga da mostrare all'utente (la stessa si può incollare in un prompt dei comandi)
pub fn riga_comando(p: &Profilo, prova: bool, thread: u32) -> String {
    let virgolette = |s: &str| if s.contains(' ') { format!("\"{s}\"") } else { s.to_string() };
    let mut s = format!(
        "robocopy {} {}",
        virgolette(&normalizza(&p.origine)),
        virgolette(&normalizza(&p.destinazione))
    );
    for a in argomenti(p, prova, thread) {
        s.push(' ');
        s.push_str(&virgolette(&a));
    }
    s
}

// ---------------------------------------------------------------- lettura del registro

/// Legge il registro (UTF-16) man mano che Robocopy lo scrive
struct Lettore {
    percorso: PathBuf,
    offset: u64,
    grezzo: Vec<u8>,
    resto: String,
    iniziato: bool,
}

impl Lettore {
    fn nuovo(percorso: PathBuf) -> Self {
        Lettore { percorso, offset: 0, grezzo: Vec::new(), resto: String::new(), iniziato: false }
    }

    /// Per il secondo passaggio, che Robocopy scrive in fondo allo stesso registro
    fn da_fine(percorso: PathBuf) -> Self {
        let offset = std::fs::metadata(&percorso).map(|m| m.len()).unwrap_or(0) & !1;
        Lettore { percorso, offset, grezzo: Vec::new(), resto: String::new(), iniziato: true }
    }

    fn nuove_righe(&mut self, fine: bool) -> Vec<String> {
        if let Ok(mut f) = File::open(&self.percorso) {
            if f.seek(SeekFrom::Start(self.offset)).is_ok() {
                let mut buf = Vec::new();
                if f.read_to_end(&mut buf).is_ok() {
                    self.offset += buf.len() as u64;
                    self.grezzo.extend(buf);
                }
            }
        }
        if !self.iniziato && self.grezzo.len() >= 2 {
            if self.grezzo[0] == 0xFF && self.grezzo[1] == 0xFE {
                self.grezzo.drain(0..2);
            }
            self.iniziato = true;
        }
        if !self.iniziato {
            return Vec::new();
        }
        let pari = self.grezzo.len() & !1;
        let u: Vec<u16> = self.grezzo[..pari].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        self.grezzo.drain(..pari);
        let mut testo = std::mem::take(&mut self.resto);
        testo.push_str(&String::from_utf16_lossy(&u));
        let mut v: Vec<String> = testo
            .split('\n')
            .map(|s| s.trim_end_matches('\r').replace('\u{feff}', ""))
            .collect();
        let ultima = v.pop().unwrap_or_default();
        if fine {
            if !ultima.is_empty() {
                v.push(ultima);
            }
        } else {
            self.resto = ultima;
        }
        v
    }
}

/// Le ultime righe del registro, per la tabella finale
fn coda_registro(percorso: &Path) -> String {
    let Ok(mut f) = File::open(percorso) else { return String::new() };
    let lunghezza = f.metadata().map(|m| m.len()).unwrap_or(0);
    let inizio = lunghezza.saturating_sub(8000) & !1;
    let mut buf = Vec::new();
    if f.seek(SeekFrom::Start(inizio)).is_err() || f.read_to_end(&mut buf).is_err() {
        return String::new();
    }
    let pari = buf.len() & !1;
    let u: Vec<u16> = buf[..pari].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&u)
}

/// La tabella finale di Robocopy (Directory, File, Byte): righe con sei numeri. Le parole sono nella lingua
/// di Windows, ma la forma è sempre la stessa: totale, copiati, ignorati, non corrispondenti, non riusciti, in più.
fn tabella(testo: &str) -> Option<[[u64; 6]; 3]> {
    let mut righe_t: Vec<[u64; 6]> = Vec::new();
    for riga in testo.lines() {
        if riga.contains('\t') {
            continue;
        }
        let Some((_, resto)) = riga.split_once(':') else { continue };
        let numeri: Vec<u64> = resto.split_whitespace().filter_map(solo_cifre).collect();
        if numeri.len() == 6 && resto.split_whitespace().count() == 6 {
            righe_t.push([numeri[0], numeri[1], numeri[2], numeri[3], numeri[4], numeri[5]]);
        }
        if righe_t.len() == 3 {
            break;
        }
    }
    if righe_t.len() == 3 {
        Some([righe_t[0], righe_t[1], righe_t[2]])
    } else {
        None
    }
}

#[derive(Default)]
struct Contatori {
    copiati: u64,
    byte: u64,
    extra: u64,
    errori: u64,
    corrente: String,
    elenco_errori: Vec<String>,
    /// le prime righe di testo del registro (i messaggi di Robocopy quando non parte)
    messaggi: Vec<String>,
    /// Robocopy scrive la riga di un file quando comincia a copiarlo: gli ultimi `k` (uno per thread) sono
    /// ancora in corso e non si contano come finiti
    in_volo: std::collections::VecDeque<u64>,
    k: usize,
    /// i file «in più» non si contano (sincronizza: nell'altro passaggio si copiano)
    ignora_extra: bool,
}

impl Contatori {
    /// (file, byte) finiti, per l'avanzamento
    fn finiti(&self) -> (u64, u64) {
        let byte_in_volo: u64 = self.in_volo.iter().sum();
        (self.copiati.saturating_sub(self.in_volo.len() as u64), self.byte.saturating_sub(byte_in_volo))
    }
}

fn e_riga_errore(r: &str) -> bool {
    let b = r.as_bytes();
    b.len() > 20 && b[4] == b'/' && b[7] == b'/' && b[10] == b' ' && b[13] == b':' && b[16] == b':' && r.contains("(0x")
}

/// Una riga del registro. Le righe dei file sono «<tab>classe<tab><tab>dimensione<tab>percorso»; la classe è
/// nella lingua di Windows ma quelle «in più» (che in specchio si cancellano) iniziano sempre con «*».
fn analizza_riga(r: &str, c: &mut Contatori, elenco: Option<&mut Vec<String>>) {
    // Con il limite di banda Robocopy scrive le percentuali sulla riga del file, separate da «\r»
    let (r, avanzamento) = r.split_once('\r').unwrap_or((r, ""));
    if e_riga_errore(r) {
        c.errori += 1;
        if c.elenco_errori.len() < 200 {
            c.elenco_errori.push(r.trim().to_string());
        }
        return;
    }
    if !r.contains('\t') {
        let testo = r.trim();
        if c.messaggi.len() < 10 && !testo.is_empty() && !testo.starts_with("---") {
            c.messaggi.push(testo.to_string());
        }
        return;
    }
    let parti: Vec<&str> = r.split('\t').collect();
    let percorso = parti.last().map(|s| s.trim()).unwrap_or("");
    if percorso.is_empty() || percorso.ends_with('\\') {
        return;
    }
    let Some(dimensione) = parti[..parti.len() - 1].iter().rev().find_map(|s| solo_cifre(s)) else { return };
    let classe = parti.iter().map(|s| s.trim()).find(|s| !s.is_empty()).unwrap_or("");
    if classe.starts_with('*') {
        if !c.ignora_extra {
            c.extra += 1;
        }
    } else {
        // percentuali ferme prima di 100: il file è rimasto a metà (fermata o errore), non è copiato
        if avanzamento.contains('%') && !avanzamento.contains("100%") {
            return;
        }
        c.copiati += 1;
        c.byte += dimensione;
        c.corrente = percorso.to_string();
        if c.k > 0 {
            c.in_volo.push_back(dimensione);
            while c.in_volo.len() > c.k {
                c.in_volo.pop_front();
            }
        }
        if let Some(e) = elenco {
            e.push(percorso.to_string());
        }
    }
}

// ---------------------------------------------------------------- l'esecuzione

#[derive(Clone, Copy, Default, Deserialize)]
pub struct Totali {
    pub file: u64,
    pub byte: u64,
}

#[derive(Serialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Riepilogo {
    pub codice: i32,
    pub copiati: u64,
    pub byte: u64,
    pub extra: u64,
    pub errori: u64,
    pub durata_ms: u64,
    pub log: String,
    pub annullato: bool,
    pub elenco_errori: Vec<String>,
    pub messaggi: Vec<String>,
}

pub struct Contesto<'a> {
    pub app: Option<&'a AppHandle>,
    pub attive: Option<Attive>,
}

/// Un file copiato: il suo percorso di origine e le due cartelle di quel passaggio
#[derive(Clone)]
pub struct Copiato {
    pub file: String,
    pub da: String,
    pub a: String,
}

/// I numeri dei passaggi già fatti (la sincronizzazione ne fa due)
#[derive(Clone, Copy, Default)]
struct Base {
    copiati: u64,
    byte: u64,
    errori: u64,
}

struct Passaggio<'a> {
    origine: &'a str,
    destinazione: &'a str,
    /// il secondo passaggio scrive in fondo allo stesso registro
    aggiungi_al_log: bool,
}

/// Un passaggio di Robocopy: lancia il programma, legge il registro mentre procede e restituisce i numeri.
#[allow(clippy::too_many_arguments)]
fn passaggio(
    ctx: &Contesto,
    id: &str,
    p: &Profilo,
    prova: bool,
    totali: Totali,
    thread: u32,
    log: &Path,
    pas: &Passaggio,
    base: Base,
    inizio_totale: Instant,
    annulla: &Arc<AtomicBool>,
) -> Result<(Riepilogo, Vec<Copiato>), String> {
    let sincronizza = p.modo == "sincronizza";
    let mut cmd = Command::new("robocopy");
    cmd.raw_arg(per_robocopy(pas.origine)).raw_arg(per_robocopy(pas.destinazione));
    for a in argomenti(p, prova, thread) {
        cmd.arg(a);
    }
    // Con /NP Robocopy ignora /IPG: con il limite di banda le percentuali vanno lasciate
    if p.banda == 0 {
        cmd.arg("/NP");
    }
    cmd.arg("/BYTES").arg("/NJH").arg("/NDL").arg("/FP");
    cmd.arg(format!("/UNILOG{}:{}", if pas.aggiungi_al_log { "+" } else { "" }, log.display()));
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.creation_flags(CREATE_NO_WINDOW);

    let inizio = Instant::now();
    let mut lettore = if pas.aggiungi_al_log { Lettore::da_fine(log.to_path_buf()) } else { Lettore::nuovo(log.to_path_buf()) };
    let mut figlio = cmd.spawn().map_err(|e| format!("avvio|{e}"))?;
    if let Some(a) = &ctx.attive {
        a.lock().unwrap().insert(id.to_string(), (figlio.id(), annulla.clone()));
    }

    let mut c = Contatori::default();
    // nella prova a vuoto non si copia niente: nessun file è «in corso». Con il limite di banda la riga di un
    // file si chiude solo quando è finito (le percentuali stanno in mezzo), quindi neanche lì
    c.k = if prova || p.banda > 0 { 0 } else { thread as usize };
    c.ignora_extra = sincronizza;
    let mut elenco: Vec<String> = Vec::new();
    let mut nuove: Vec<String> = Vec::new();
    let mut ultimo_invio = Instant::now() - Duration::from_secs(1);
    let mut codice: i32 = -1;

    let emetti = |c: &Contatori, nuove: &mut Vec<String>| {
        if let Some(app) = ctx.app {
            let (finiti, byte_finiti) = c.finiti();
            let _ = app.emit(
                "rc-progresso",
                serde_json::json!({
                    "id": id,
                    "copiati": base.copiati + finiti, "byte": base.byte + byte_finiti,
                    "extra": c.extra, "errori": base.errori + c.errori,
                    "corrente": c.corrente,
                    "totaleFile": totali.file, "totaleByte": totali.byte,
                    "trascorsoMs": inizio_totale.elapsed().as_millis() as u64,
                    "righe": nuove,
                }),
            );
        }
        nuove.clear();
    };

    loop {
        let finito = match figlio.try_wait() {
            Ok(Some(s)) => {
                codice = s.code().unwrap_or(-1);
                true
            }
            Ok(None) => false,
            Err(_) => true,
        };
        for r in lettore.nuove_righe(finito) {
            analizza_riga(&r, &mut c, if prova { None } else { Some(&mut elenco) });
            let r = r.split('\r').next().unwrap_or_default();
            if nuove.len() < 400 && !r.trim().is_empty() {
                nuove.push(r.to_string());
            }
        }
        // con il limite di banda il file in corso si vede già nella riga non ancora chiusa
        if p.banda > 0 && !finito {
            if let Some(nome) = lettore.resto.split_once('\r').and_then(|(riga, _)| riga.rsplit_once('\t')) {
                c.corrente = nome.1.trim().to_string();
            }
        }
        if finito {
            break;
        }
        if ultimo_invio.elapsed() >= Duration::from_millis(300) {
            emetti(&c, &mut nuove);
            ultimo_invio = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Robocopy è finito: nessun file è più in corso (se non è stata una fermata)
    if !annulla.load(Ordering::SeqCst) {
        c.in_volo.clear();
    }
    emetti(&c, &mut nuove);

    // In sincronizzazione i file «in più» (solo da una parte) non sono un'anomalia: si copiano nell'altro verso
    if sincronizza && codice >= 0 {
        codice &= !2;
    }
    let mut r = Riepilogo {
        codice,
        copiati: c.copiati,
        byte: c.byte,
        extra: c.extra,
        errori: c.errori,
        durata_ms: inizio.elapsed().as_millis() as u64,
        log: log.to_string_lossy().to_string(),
        annullato: annulla.load(Ordering::SeqCst),
        elenco_errori: c.elenco_errori,
        messaggi: c.messaggi,
    };
    // I numeri della tabella finale sono quelli sicuri (quelli delle righe sono una stima: Robocopy scrive la
    // riga di un file quando comincia a copiarlo)
    if let Some(t) = tabella(&coda_registro(log)) {
        r.copiati = t[1][1];
        r.byte = t[2][1];
        r.extra = if sincronizza { 0 } else { t[1][5] };
        r.errori = r.errori.max(t[1][4]);
    }
    let copiati = elenco
        .into_iter()
        .map(|file| Copiato { file, da: pas.origine.to_string(), a: pas.destinazione.to_string() })
        .collect();
    Ok((r, copiati))
}

/// Esegue Robocopy e aspetta la fine. Con `prova` fa solo l'elenco di ciò che farebbe (`/L`).
/// «Sincronizza» fa due passaggi: origine → destinazione e poi destinazione → origine, ognuno solo con i file
/// nuovi o più recenti (`/XO`): alla fine su entrambi i lati c'è l'ultima versione di ogni file, senza cancellare.
/// Restituisce anche l'elenco dei file copiati per il controllo con hash.
pub fn esegui(
    ctx: &Contesto,
    id: &str,
    p: &Profilo,
    prova: bool,
    totali: Option<Totali>,
) -> Result<(Riepilogo, Vec<Copiato>), String> {
    controlla(p)?;
    rete::collega_per(&[&p.origine, &p.destinazione])?;
    let origine = normalizza(&p.origine);
    let destinazione = normalizza(&p.destinazione);
    if !per_fs(&origine).exists() {
        return Err("origine_mancante".into());
    }
    let sincronizza = p.modo == "sincronizza";
    if sincronizza && !prova {
        // si copia anche dalla destinazione: se non c'è ancora la si crea
        let _ = std::fs::create_dir_all(per_fs(&destinazione));
    }
    let thread = if p.thread == 0 { thread_automatici(p).thread } else { p.thread };

    let cartella = dati::cartella_registri();
    std::fs::create_dir_all(&cartella).map_err(|e| format!("io|{e}"))?;
    let (marca, _) = dati::adesso();
    let log = if prova {
        cartella.join("_prova.log")
    } else {
        cartella.join(format!("{marca}_{}.log", dati::nome_sicuro(&p.nome)))
    };
    let _ = std::fs::remove_file(&log);

    // Il segnale di fermata vale per tutti i passaggi; fra uno e l'altro il numero del processo è 0
    let annulla = Arc::new(AtomicBool::new(false));
    if let Some(a) = &ctx.attive {
        a.lock().unwrap().insert(id.to_string(), (0, annulla.clone()));
    }
    let inizio = Instant::now();
    let totali = totali.unwrap_or_default();

    let risultato = (|| -> Result<(Riepilogo, Vec<Copiato>), String> {
        let primo = Passaggio { origine: &origine, destinazione: &destinazione, aggiungi_al_log: false };
        let (mut r1, mut e1) = passaggio(ctx, id, p, prova, totali, thread, &log, &primo, Base::default(), inizio, &annulla)?;
        if !sincronizza || r1.annullato || annulla.load(Ordering::SeqCst) || r1.codice < 0 || r1.codice >= 16 {
            return Ok((r1, e1));
        }
        let base = Base { copiati: r1.copiati, byte: r1.byte, errori: r1.errori };
        let secondo = Passaggio { origine: &destinazione, destinazione: &origine, aggiungi_al_log: true };
        let (r2, e2) = passaggio(ctx, id, p, prova, totali, thread, &log, &secondo, base, inizio, &annulla)?;
        r1.codice = if r2.codice < 0 { -1 } else { r1.codice.max(r2.codice) };
        r1.copiati += r2.copiati;
        r1.byte += r2.byte;
        r1.errori += r2.errori;
        r1.extra = 0;
        r1.durata_ms = inizio.elapsed().as_millis() as u64;
        r1.annullato = r1.annullato || r2.annullato;
        r1.elenco_errori.extend(r2.elenco_errori);
        e1.extend(e2);
        Ok((r1, e1))
    })();
    if let Some(a) = &ctx.attive {
        a.lock().unwrap().remove(id);
    }
    risultato
}

/// Ferma una copia: Robocopy e i suoi thread. Si può rilanciare: salta ciò che ha già copiato.
pub fn ferma(attive: &Attive, id: &str) -> bool {
    let voce = attive.lock().unwrap().get(id).cloned();
    match voce {
        Some((pid, annulla)) => {
            annulla.store(true, Ordering::SeqCst);
            // pid 0: fra un passaggio e l'altro; basta il segnale, il passaggio dopo non parte
            if pid != 0 {
                let _ = Command::new("taskkill")
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            true
        }
        None => false,
    }
}

// ---------------------------------------------------------------- senza finestra (copie pianificate)

/// «SimpleRobocopy.exe --esegui <id>»: lancia il profilo e scrive il risultato nella cronologia.
/// Restituisce il codice di uscita di Robocopy (0-7 vanno bene).
pub fn senza_finestra(id: &str) -> i32 {
    let dati_json: serde_json::Value = serde_json::from_str(&dati::leggi(&dati::file_dati())).unwrap_or_default();
    let profilo = dati_json
        .get("profili")
        .and_then(|p| p.as_array())
        .and_then(|v| v.iter().find(|p| p.get("id").and_then(|i| i.as_str()) == Some(id)))
        .and_then(|p| serde_json::from_value::<Profilo>(p.clone()).ok());
    let Some(p) = profilo else {
        return 99;
    };
    let ctx = Contesto { app: None, attive: None };
    let (_, quando) = dati::adesso();
    let esito = esegui(&ctx, &format!("auto-{id}"), &p, false, None);
    let voce = match &esito {
        Ok((r, _)) => serde_json::json!({
            "quando": quando, "profilo": p.nome, "modo": p.modo, "origine": p.origine, "destinazione": p.destinazione,
            "codice": r.codice, "copiati": r.copiati, "byte": r.byte, "extra": r.extra, "errori": r.errori,
            "durataMs": r.durata_ms, "log": r.log, "pianificata": true,
        }),
        Err(e) => serde_json::json!({
            "quando": quando, "profilo": p.nome, "modo": p.modo, "origine": p.origine, "destinazione": p.destinazione,
            "codice": -2, "errore": e, "pianificata": true,
        }),
    };
    dati::cronologia_aggiungi(voce);
    match esito {
        Ok((r, _)) => r.codice,
        Err(_) => 98,
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    /// Le righe come le scrive Robocopy senza /NP (limite di banda): le percentuali stanno sulla riga del file
    #[test]
    fn righe_con_le_percentuali() {
        let mut c = Contatori::default();
        let mut elenco = Vec::new();
        for r in [
            "\t    Nuovo file\t\t 1048576\tC:\\da\\due file 100%.bin\r 25%  \r 50%  \r 75%  \r100%  ",
            "\t    Nuovo file\t\t       0\tC:\\da\\vuoto.txt",
            "\t    Nuovo file\t\t 2097152\tC:\\da\\fermato 100%.bin\r 12%  \r 25%  ",
        ] {
            analizza_riga(r, &mut c, Some(&mut elenco));
        }
        assert_eq!(elenco, ["C:\\da\\due file 100%.bin", "C:\\da\\vuoto.txt"]);
        assert_eq!((c.copiati, c.byte), (2, 1_048_576));
        assert_eq!(c.finiti(), (2, 1_048_576));
    }
}
