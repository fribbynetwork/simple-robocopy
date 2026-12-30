// SPDX-License-Identifier: GPL-3.0-or-later
'use strict';

const TAURI = window.__TAURI__;
const invoke = TAURI.core.invoke;
const listen = TAURI.event.listen;
const $ = (q) => document.querySelector(q);
const $$ = (q) => [...document.querySelectorAll(q)];

// La X in alto a destra fa come il pulsante indicato in data-come («Chiudi», «Annulla» o «Più tardi»)
document.addEventListener('click', (e) => {
  const x = e.target.closest('.x-chiudi');
  if (!x) return;
  const pulsante = document.getElementById(x.dataset.come);
  if (pulsante) pulsante.click(); else x.closest('dialog').close();
});

// ---------------------------------------------------------------- dati

let dati = { versione: 1, profili: [], connessioni: [], impostazioni: { lingua: 'auto', tema: 'auto', ultimo: '', aggiornamenti: true, aggControllo: 0, aggSaltata: '' } };
let sistema = {};
let corrente = null; // il profilo aperto
let timerSalva = null;

const GIORNI = ['MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT', 'SUN'];

function idCasuale() {
  const a = new Uint8Array(5);
  crypto.getRandomValues(a);
  return [...a].map((b) => b.toString(16).padStart(2, '0')).join('');
}

function profiloNuovo() {
  return {
    id: idCasuale(), nome: t('profile.new'), origine: '', destinazione: '', modo: 'copia', thread: 0,
    tentativi: 2, attesa: 2, riprendibile: false, nonBufferizzato: false, fft: false, compressione: false,
    saltaGiunzioni: true, copia: 'DAT', dcopy: 'DAT', soloPiuNuovi: false, escludiCartelle: '', escludiFile: '',
    etaMin: '', etaMax: '', dimMin: '', dimMax: '', banda: 0, extra: '', contaPrima: true, verifica: 'no',
    pianificazione: { attiva: false, frequenza: 'giorno', ora: '02:00', giorni: ['MON'], giornoMese: 1, ogniOre: 6 },
  };
}

async function caricaDati() {
  try {
    const testo = await invoke('leggi_dati');
    if (testo.trim()) {
      const d = JSON.parse(testo);
      dati = Object.assign(dati, d);
      dati.impostazioni = Object.assign({ lingua: 'auto', tema: 'auto', ultimo: '', aggiornamenti: true, aggControllo: 0, aggSaltata: '' }, d.impostazioni || {});
      dati.profili = Array.isArray(d.profili) ? d.profili : [];
      dati.connessioni = Array.isArray(d.connessioni) ? d.connessioni : [];
    }
  } catch (e) { /* file nuovo o rovinato: si riparte da zero */ }
}

async function salvaSubito() {
  clearTimeout(timerSalva);
  timerSalva = null;
  try { await invoke('salva_dati', { json: JSON.stringify(dati, null, 1) }); } catch (e) { mostraErrore(e); }
}

function salvaPresto() {
  clearTimeout(timerSalva);
  timerSalva = setTimeout(salvaSubito, 400);
}

// ---------------------------------------------------------------- utilità

function esc(s) { return String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c])); }

function fmtByte(n) {
  if (!isFinite(n) || n < 0) n = 0;
  const u = lingua === 'fr' ? ['o', 'Ko', 'Mo', 'Go', 'To'] : ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return (i === 0 ? String(Math.round(n)) : n.toFixed(n >= 100 ? 0 : 1)) + ' ' + u[i];
}

function fmtDurata(ms) {
  let s = Math.max(0, Math.round(ms / 1000));
  const h = Math.floor(s / 3600); s -= h * 3600;
  const m = Math.floor(s / 60); s -= m * 60;
  if (h) return h + ' h ' + String(m).padStart(2, '0') + ' min';
  if (m) return m + ' min ' + String(s).padStart(2, '0') + ' s';
  return s + ' s';
}

const fmtN = (n) => Number(n).toLocaleString(LINGUE[lingua]);

/** Un errore del programma («codice» o «codice|argomento») nella lingua scelta */
function errTesto(e) {
  const s = String(e);
  const [codice, ...resto] = s.split('|');
  if (codice === 'rete' || codice === 'agg') {
    const tipo = resto[0] || 'altro';
    return t('err.' + codice + '_' + tipo, resto.slice(1).join('|'));
  }
  if (codice === 'pian') {
    const k = 'err.pian_' + (resto[0] || '');
    if (T.it[k]) return t(k);
    return t('err.pian', resto.join('|'));
  }
  const k = 'err.' + codice;
  if (T.it[k]) return t(k, resto.join('|'));
  return t('err.generico', s);
}

function mostraErrore(e) {
  return conferma({ titolo: t('dlg.error'), testo: errTesto(e), soloOk: true });
}

/** Finestra di conferma: restituisce true se l'utente continua. */
function conferma({ titolo, testo, casella, pericolo, soloOk }) {
  return new Promise((risolvi) => {
    const d = $('#conferma');
    $('#c-titolo').textContent = titolo;
    $('#c-testo').textContent = testo;
    const riga = $('#c-casella-riga');
    riga.hidden = !casella;
    $('#c-casella').checked = false;
    if (casella) $('#c-casella-testo').textContent = casella;
    const si = $('#c-si'), no = $('#c-no');
    si.disabled = !!casella;
    no.hidden = !!soloOk;
    si.classList.toggle('pericolo', !!pericolo);
    si.classList.toggle('primario', !pericolo);
    si.textContent = soloOk ? t('dlg.close') : t('dlg.ok');
    const finito = (v) => {
      d.close();
      si.onclick = no.onclick = null;
      $('#c-casella').onchange = null;
      d.oncancel = null;
      risolvi(v);
    };
    $('#c-casella').onchange = () => { si.disabled = !$('#c-casella').checked; };
    si.onclick = () => finito(true);
    no.onclick = () => finito(false);
    d.oncancel = (ev) => { ev.preventDefault(); finito(false); };
    d.showModal();
  });
}

// ---------------------------------------------------------------- tema e lingua

function applicaTema() {
  const t_ = dati.impostazioni.tema;
  if (t_ === 'light' || t_ === 'dark') document.documentElement.dataset.tema = t_;
  else delete document.documentElement.dataset.tema;
}

function applicaLingua() {
  lingua = sceltaLingua(dati.impostazioni.lingua);
  traduciPagina();
  disegnaGiorni();
  if (sistema.compress !== undefined) $('#compress-d').textContent = sistema.compress ? t('f.compress_d') : t('f.compress_no');
  if (corrente) scriviForm(corrente);
  disegnaElenco();
  aggiornaAnteprima();
}

// ---------------------------------------------------------------- elenco dei profili

function disegnaElenco() {
  const ul = $('#elenco-profili');
  ul.textContent = '';
  for (const p of dati.profili) {
    const li = document.createElement('li');
    const nome = document.createElement('span');
    nome.className = 'nome';
    nome.textContent = p.nome || t('profile.none_name');
    li.appendChild(nome);
    li.title = (p.origine || '') + ' → ' + (p.destinazione || '');
    if (corrente && p.id === corrente.id) li.classList.add('attivo');
    if (p.pianificazione && p.pianificazione.attiva) {
      // piccolo orologio disegnato (non l'emoji, che si allinea male), a destra e al centro della riga
      const ns = 'http://www.w3.org/2000/svg';
      const svg = document.createElementNS(ns, 'svg');
      svg.setAttribute('viewBox', '0 0 24 24');
      svg.setAttribute('class', 'orologio');
      svg.setAttribute('aria-label', t('side.scheduled'));
      const cerchio = document.createElementNS(ns, 'circle');
      cerchio.setAttribute('cx', '12'); cerchio.setAttribute('cy', '12'); cerchio.setAttribute('r', '9');
      const lancette = document.createElementNS(ns, 'path');
      lancette.setAttribute('d', 'M12 7v5l3 2');
      svg.append(cerchio, lancette);
      li.appendChild(svg);
    }
    li.onclick = () => apriProfilo(p.id);
    ul.appendChild(li);
  }
  $('#vuoto').hidden = dati.profili.length > 0;
  $('#scheda').hidden = !corrente;
}

function apriProfilo(id) {
  if (st.inCorso) return;
  corrente = dati.profili.find((p) => p.id === id) || null;
  dati.impostazioni.ultimo = corrente ? corrente.id : '';
  if (corrente) scriviForm(corrente);
  disegnaElenco();
  azzeraEsecuzione();
  aggiornaAnteprima();
  aggiornaStatoPian();
  aggiornaPulsanti();
  salvaPresto();
}

// ---------------------------------------------------------------- modulo

function getPath(o, percorso) { return percorso.split('.').reduce((a, k) => (a == null ? a : a[k]), o); }
function setPath(o, percorso, v) {
  const parti = percorso.split('.');
  const ultimo = parti.pop();
  const dest = parti.reduce((a, k) => a[k], o);
  dest[ultimo] = v;
}

function disegnaGiorni() {
  const box = $('#pian-settimana');
  box.textContent = '';
  for (const g of GIORNI) {
    const l = document.createElement('label');
    l.className = 'giorno';
    const c = document.createElement('input');
    c.type = 'checkbox';
    c.dataset.giorno = g;
    c.onchange = leggiEAggiorna;
    l.append(c, document.createTextNode(t('day.' + g)));
    box.appendChild(l);
  }
}

function scriviForm(p) {
  for (const el of $$('[data-campo]')) {
    const v = getPath(p, el.dataset.campo);
    if (el.type === 'radio') el.checked = v === el.value;
    else if (el.type === 'checkbox') el.checked = !!v;
    else el.value = v == null ? '' : v;
  }
  $('#thread-modo').value = p.thread > 0 ? 'manuale' : 'auto';
  $('#thread-n').value = p.thread > 0 ? p.thread : '';
  for (const c of $$('[data-giorno]')) c.checked = (p.pianificazione.giorni || []).includes(c.dataset.giorno);
  aggiornaVisibilita();
}

function leggiForm() {
  const p = corrente;
  for (const el of $$('[data-campo]')) {
    const nome = el.dataset.campo;
    if (el.type === 'radio') { if (el.checked) setPath(p, nome, el.value); }
    else if (el.type === 'checkbox') setPath(p, nome, el.checked);
    else if (el.type === 'number') {
      const grezzo = el.value.trim();
      const numerici = ['tentativi', 'attesa', 'banda', 'pianificazione.giornoMese', 'pianificazione.ogniOre'];
      if (numerici.includes(nome)) setPath(p, nome, grezzo === '' ? 0 : Math.max(0, parseInt(grezzo, 10) || 0));
      else setPath(p, nome, grezzo === '' ? '' : String(Math.max(0, parseInt(grezzo, 10) || 0)));
    } else setPath(p, nome, el.value);
  }
  p.thread = $('#thread-modo').value === 'manuale'
    ? Math.min(128, Math.max(1, parseInt($('#thread-n').value, 10) || 8))
    : 0;
  p.pianificazione.giorni = $$('[data-giorno]').filter((c) => c.checked).map((c) => c.dataset.giorno);
  return p;
}

function aggiornaVisibilita() {
  const f = $('[data-campo="pianificazione.frequenza"]').value;
  $('#pian-settimana').hidden = f !== 'settimana';
  $('#pian-mese').hidden = f !== 'mese';
  $('#pian-ore').hidden = f !== 'ore';
  $('#pian-campi').classList.toggle('spento', !$('[data-campo="pianificazione.attiva"]').checked);
  $('#thread-n').hidden = $('#thread-modo').value !== 'manuale';
  const modo = (document.querySelector('input[name="modo"]:checked') || {}).value;
  const av = $('#avviso-modo');
  av.hidden = !(modo === 'specchio' || modo === 'sposta' || modo === 'sincronizza');
  av.classList.toggle('info', modo === 'sincronizza');
  av.textContent = modo === 'specchio' ? t('warn.mirror') : modo === 'sposta' ? t('warn.move') : modo === 'sincronizza' ? t('warn.sync') : '';
  const comp = $('[data-campo="compressione"]');
  if (sistema.compress === false) { comp.disabled = true; comp.checked = false; }
  for (const el of $$('.modo')) el.classList.toggle('scelto', el.querySelector('input').checked);
}

let timerAnteprima = null;
function aggiornaAnteprima() {
  clearTimeout(timerAnteprima);
  timerAnteprima = setTimeout(async () => {
    if (!corrente) return;
    try {
      const profilo = JSON.parse(JSON.stringify(corrente));
      $('#comando').textContent = await invoke('rc_comando', { profilo, prova: false });
      const info = await invoke('thread_auto', { profilo });
      const el = $('#thread-info');
      if (profilo.banda > 0) {
        el.textContent = t('thread.info_ipg');
      } else if (profilo.thread === 0) {
        const cpu = sistema.processore ? t('thread.cpu', sistema.processore) : '';
        const motivo = !info.rete ? t('thread.local') : info.rttMs != null && info.rttMs >= 4 ? t('thread.net_rtt', info.rttMs) : t('thread.net');
        el.textContent = t('thread.info_auto', info.thread, info.logici, cpu, motivo);
      } else {
        el.textContent = t('thread.info_manual', profilo.thread);
      }
    } catch (e) { /* durante la scrittura i dati possono essere a metà */ }
  }, 120);
}

function leggiEAggiorna() {
  if (!corrente) return;
  leggiForm();
  aggiornaVisibilita();
  disegnaElenco();
  aggiornaAnteprima();
  salvaPresto();
}

function collegaModulo() {
  for (const el of $$('[data-campo], #thread-modo, #thread-n')) {
    el.addEventListener('input', leggiEAggiorna);
    el.addEventListener('change', leggiEAggiorna);
  }
  for (const b of $$('.sfoglia')) {
    b.onclick = async () => {
      const campo = $(`[data-campo="${b.dataset.per}"]`);
      const scelta = await invoke('scegli_cartella', { iniziale: campo.value });
      if (scelta) { campo.value = scelta; leggiEAggiorna(); }
    };
  }
  $('#p-nas').onclick = () => {
    Object.assign(corrente, { thread: 0, tentativi: 2, attesa: 2, fft: true, riprendibile: false, nonBufferizzato: false, copia: 'DAT', saltaGiunzioni: true });
    scriviForm(corrente); leggiEAggiorna();
  };
  $('#p-locale').onclick = () => {
    Object.assign(corrente, { thread: 0, tentativi: 2, attesa: 2, fft: false, riprendibile: false, nonBufferizzato: false, copia: 'DAT' });
    scriviForm(corrente); leggiEAggiorna();
  };
  $('#b-copia-comando').onclick = async () => {
    try { await navigator.clipboard.writeText($('#comando').textContent); } catch (e) { return; }
    const b = $('#b-copia-comando'); const prima = b.textContent;
    b.textContent = t('f.copied'); setTimeout(() => { b.textContent = prima; }, 1200);
  };
  $('#nuovo').onclick = () => {
    if (st.inCorso) return;
    const p = profiloNuovo();
    dati.profili.push(p);
    apriProfilo(p.id);
    $('[data-campo="nome"]').select();
  };
  $('#b-duplica').onclick = () => {
    if (st.inCorso || !corrente) return;
    const c = JSON.parse(JSON.stringify(corrente));
    c.id = idCasuale();
    c.nome = t('profile.copy_of', corrente.nome);
    c.pianificazione.attiva = false;
    dati.profili.push(c);
    apriProfilo(c.id);
  };
  $('#b-elimina').onclick = async () => {
    if (st.inCorso || !corrente) return;
    const ok = await conferma({ titolo: t('confirm.delete_title'), testo: t('confirm.delete_text', corrente.nome), pericolo: true });
    if (!ok) return;
    const era = corrente;
    if (era.pianificazione.attiva) {
      era.pianificazione.attiva = false;
      try { await invoke('pian_applica', { profilo: era }); } catch (e) { /* non c'era */ }
    }
    dati.profili = dati.profili.filter((p) => p.id !== era.id);
    corrente = null;
    await salvaSubito();
    if (dati.profili.length) apriProfilo(dati.profili[0].id); else { disegnaElenco(); aggiornaPulsanti(); }
  };
  $('#b-pian').onclick = async () => {
    if (!corrente) return;
    leggiForm();
    try {
      await invoke('pian_applica', { profilo: JSON.parse(JSON.stringify(corrente)) });
      await salvaSubito();
      $('#pian-stato').textContent = corrente.pianificazione.attiva ? t('s.applied') : t('s.removed');
      setTimeout(aggiornaStatoPian, 1500);
    } catch (e) { mostraErrore(e); }
  };
}

async function aggiornaStatoPian() {
  const el = $('#pian-stato');
  if (!corrente) return;
  try {
    const prossima = await invoke('pian_stato', { id: corrente.id });
    el.textContent = prossima == null ? t('s.none') : prossima ? t('s.next', prossima) : t('s.applied');
  } catch (e) { el.textContent = ''; }
}

// ---------------------------------------------------------------- esecuzione

const st = { inCorso: false, id: '', fase: '', inizio: 0, totali: null, ultimoLog: '', fermata: false };

function aggiornaPulsanti() {
  const lavoro = st.inCorso;
  $('#b-avvia').disabled = lavoro || !corrente;
  $('#b-prova').disabled = lavoro || !corrente;
  $('#b-stop').hidden = !lavoro;
  $('#nuovo').disabled = lavoro;
  $('#b-duplica').disabled = lavoro;
  $('#b-elimina').disabled = lavoro;
  $('#modulo').classList.toggle('bloccato', lavoro);
}

function azzeraEsecuzione() {
  $('#registro').textContent = '';
  $('#risultato').hidden = true;
  $('#risultato').textContent = '';
  $('#risultato').className = 'risultato';
  $('#numeri').textContent = '';
  $('#corrente').textContent = '';
  $('#fase').textContent = '';
  impostaBarra(0, false);
  $('#b-apri-log').hidden = true;
  st.ultimoLog = '';
}

function impostaBarra(frazione, indeterminata) {
  const b = $('#barra');
  b.classList.toggle('indeterminata', !!indeterminata);
  $('#barra-piena').style.width = indeterminata ? '' : Math.max(0, Math.min(1, frazione)) * 100 + '%';
}

function impostaFase(f) {
  st.fase = f;
  $('#fase').textContent = t('phase.' + f);
}

function aggiungiRighe(righe) {
  if (!righe || !righe.length) return;
  const pre = $('#registro');
  const vicino = pre.scrollHeight - pre.scrollTop - pre.clientHeight < 40;
  pre.textContent += righe.join('\n') + '\n';
  if (pre.textContent.length > 120000) pre.textContent = pre.textContent.slice(-80000);
  if (vicino) pre.scrollTop = pre.scrollHeight;
}

function mostraRisultato(testo, tipo, dettagli) {
  const r = $('#risultato');
  r.hidden = false;
  r.className = 'risultato ' + tipo;
  r.textContent = '';
  const p = document.createElement('div');
  p.className = 'r-testo';
  p.textContent = testo;
  r.appendChild(p);
  for (const d of dettagli || []) {
    const q = document.createElement('div');
    q.className = 'r-dettaglio';
    q.textContent = d;
    r.appendChild(q);
  }
  return r;
}

function aggiungiRisultato(testo, tipo, dettagli) {
  const r = $('#risultato');
  if (r.hidden) return mostraRisultato(testo, tipo, dettagli);
  const q = document.createElement('div');
  q.className = 'r-riga ' + tipo;
  q.textContent = testo;
  r.appendChild(q);
  for (const d of dettagli || []) {
    const x = document.createElement('div');
    x.className = 'r-dettaglio';
    x.textContent = d;
    r.appendChild(x);
  }
}

listen('rc-progresso', (ev) => {
  const e = ev.payload;
  if (!st.inCorso || !e.id.startsWith(st.id)) return;
  aggiungiRighe(e.righe);
  const trascorso = e.trascorsoMs;
  const parti = [];
  let frazione = 0;
  let determinata = false;
  const t_ = st.totali;
  if (st.fase === 'copy' && t_ && (t_.byte > 0 || t_.file > 0)) {
    determinata = true;
    frazione = t_.byte > 0 ? e.byte / t_.byte : e.copiati / t_.file;
    parti.push(t('num.files_of', fmtN(e.copiati), fmtN(t_.file)));
    parti.push(fmtByte(e.byte) + ' / ' + fmtByte(t_.byte));
  } else {
    parti.push(t('num.files', fmtN(e.copiati)));
    parti.push(fmtByte(e.byte));
  }
  if (trascorso > 1500 && e.byte > 0) {
    const veloc = e.byte / (trascorso / 1000);
    parti.push(t('num.speed', fmtByte(veloc)));
    if (determinata && t_.byte > e.byte) parti.push(t('num.eta', fmtDurata(((t_.byte - e.byte) / veloc) * 1000)));
  }
  parti.push(t('num.elapsed', fmtDurata(trascorso)));
  if (e.extra) parti.push(st.fase === 'copy' && dati.profili && corrente && corrente.modo === 'specchio' ? t('num.would_delete', fmtN(e.extra)) : t('num.extra', fmtN(e.extra)));
  if (e.errori) parti.push(t('num.errors', fmtN(e.errori)));
  $('#numeri').textContent = parti.join('  ·  ');
  $('#corrente').textContent = e.corrente || '';
  impostaBarra(frazione, !determinata);
});

listen('rc-verifica', (ev) => {
  const e = ev.payload;
  if (!st.inCorso || !e.id.startsWith(st.id)) return;
  $('#numeri').textContent = t('num.verify', fmtN(e.fatti), fmtN(e.totale)) + '  ·  ' + fmtByte(e.byte);
  impostaBarra(e.totale ? e.fatti / e.totale : 0, false);
});

function esito(r) {
  if (r.annullato) return 'fermato';
  const c = r.codice;
  if (c < 0 || c >= 16) return 'grave';
  if (c >= 8) return 'errori';
  if (c & 4) return 'attenzione';
  if (c === 0) return 'niente';
  return 'ok';
}

function dataLocale() {
  const d = new Date();
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

async function lancia(prova) {
  if (st.inCorso || !corrente) return;
  if (!sistema.robocopy) { mostraErrore('no_robocopy'); return; }
  const p = JSON.parse(JSON.stringify(leggiForm()));
  await salvaSubito();
  st.id = 'r' + Date.now();
  st.inCorso = true;
  st.fermata = false;
  st.totali = null;
  azzeraEsecuzione();
  aggiornaPulsanti();
  st.inizio = Date.now();
  const distruttivo = p.modo === 'specchio' || p.modo === 'sposta';
  try {
    let totali = null;
    let conteggio = null;
    if (!prova && p.contaPrima) {
      impostaFase('count');
      impostaBarra(0, true);
      conteggio = await invoke('rc_esegui', { id: st.id + 'c', profilo: p, prova: true, totali: null });
      if (conteggio.annullato) { finitoFermato(); return; }
      if (conteggio.codice >= 8 || conteggio.codice < 0) { riepilogoFinale(conteggio, p, false); return; }
      totali = { file: conteggio.copiati, byte: conteggio.byte };
      $('#registro').textContent = '';
      if (totali.file === 0 && conteggio.extra === 0) {
        mostraRisultato(t('res.nothing'), 'niente');
        impostaBarra(1, false);
        impostaFase('idle');
        $('#numeri').textContent = '';
        return;
      }
    }
    if (!prova && distruttivo) {
      let testo = t(p.modo === 'specchio' ? 'confirm.mirror_text' : 'confirm.move_text', p.origine, p.destinazione);
      if (p.modo === 'specchio' && conteggio) testo += t('confirm.mirror_count', fmtN(conteggio.extra));
      const ok = await conferma({
        titolo: t(p.modo === 'specchio' ? 'confirm.mirror_title' : 'confirm.move_title'),
        testo,
        casella: t(p.modo === 'specchio' ? 'confirm.mirror_check' : 'confirm.move_check'),
        pericolo: true,
      });
      if (!ok) { impostaFase('idle'); impostaBarra(0, false); return; }
    }
    st.totali = totali;
    st.inizio = Date.now();
    impostaFase(prova ? 'dry' : 'copy');
    impostaBarra(0, !totali);
    const r = await invoke('rc_esegui', { id: st.id, profilo: p, prova, totali });
    st.ultimoLog = r.log;
    if (r.annullato) { finitoFermato(r); return; }
    riepilogoFinale(r, p, prova);
    if (!prova && r.codice >= 0 && r.codice < 16) await verifica(p, r);
    if (!prova) await registraCronologia(p, r);
  } catch (e) {
    impostaFase('idle');
    mostraErrore(e);
  } finally {
    st.inCorso = false;
    aggiornaPulsanti();
  }
}

function finitoFermato(r) {
  impostaFase('idle');
  mostraRisultato(t('res.stopped'), 'attenzione');
  if (r && r.log) { st.ultimoLog = r.log; $('#b-apri-log').hidden = false; }
}

function riepilogoFinale(r, p, prova) {
  impostaFase('idle');
  $('#corrente').textContent = '';
  if (r.log) { st.ultimoLog = r.log; $('#b-apri-log').hidden = false; }
  const dettagli = [];
  if ((r.codice < 0 || r.codice >= 16) && r.messaggi && r.messaggi.length) dettagli.push(...r.messaggi.slice(0, 6));
  if (r.elencoErrori && r.elencoErrori.length) {
    dettagli.push(t('res.errors_list'));
    dettagli.push(...r.elencoErrori.slice(0, 12));
    if (r.elencoErrori.length > 12) dettagli.push('…');
  }
  impostaBarra(1, false);
  if (prova) {
    if (r.copiati === 0 && r.extra === 0) { mostraRisultato(t('res.dry_nothing'), 'niente', dettagli); return; }
    const testo = p.modo === 'specchio'
      ? t('res.dry_mirror', fmtN(r.copiati), fmtByte(r.byte), fmtN(r.extra))
      : p.modo === 'sincronizza'
        ? t('res.dry_sync', fmtN(r.copiati), fmtByte(r.byte))
        : t('res.dry', fmtN(r.copiati), fmtByte(r.byte), fmtN(r.extra));
    mostraRisultato(testo, r.errori ? 'errori' : 'ok', dettagli);
    return;
  }
  const k = esito(r);
  const testi = {
    niente: t('res.nothing'),
    ok: r.extra && p.modo !== 'specchio' ? t('res.ok_extra') : t('res.ok'),
    attenzione: t('res.warn'),
    errori: t('res.errors'),
    grave: t('res.fatal'),
  };
  const classe = { niente: 'niente', ok: 'ok', attenzione: 'attenzione', errori: 'errori', grave: 'errori' }[k];
  mostraRisultato(testi[k], classe, dettagli);
  if (r.copiati > 0) {
    const media = r.durataMs > 1000 ? fmtByte(r.byte / (r.durataMs / 1000)) : fmtByte(r.byte);
    aggiungiRisultato(t('res.summary', fmtN(r.copiati), fmtByte(r.byte), fmtDurata(r.durataMs), media), 'neutro');
  }
  if (p.modo === 'specchio' && r.extra > 0 && k !== 'grave') aggiungiRisultato(t('res.deleted', fmtN(r.extra)), 'neutro');
}

async function verifica(p, r) {
  if (p.verifica === 'veloce') {
    impostaFase('verify_quick');
    impostaBarra(0, true);
    $('#numeri').textContent = '';
    const v = await invoke('rc_esegui', { id: st.id + 'v', profilo: p, prova: true, totali: null });
    impostaFase('idle');
    impostaBarra(1, false);
    if (v.annullato) { aggiungiRisultato(t('ver.stopped'), 'attenzione'); return 'interrotto'; }
    if (v.copiati > 0) { aggiungiRisultato(t('ver.quick_ko', fmtN(v.copiati)), 'errori'); return 'differenze'; }
    if (p.modo === 'specchio' && v.extra > 0) { aggiungiRisultato(t('ver.quick_extra', fmtN(v.extra)), 'errori'); return 'differenze'; }
    aggiungiRisultato(t('ver.quick_ok'), 'ok');
    return 'ok';
  }
  if (p.verifica === 'hash') {
    if (p.modo === 'sposta') { aggiungiRisultato(t('ver.hash_skip_move'), 'attenzione'); return 'saltato'; }
    if (r.copiati === 0) { aggiungiRisultato(t('ver.hash_none'), 'niente'); return 'niente'; }
    impostaFase('verify_hash');
    impostaBarra(0, false);
    const h = await invoke('rc_hash', { id: st.id + 'h' });
    impostaFase('idle');
    impostaBarra(1, false);
    if (h.annullato) { aggiungiRisultato(t('ver.stopped'), 'attenzione'); return 'interrotto'; }
    const problemi = h.differenti.length + h.mancanti.length + h.errori.length;
    if (!problemi) { aggiungiRisultato(t('ver.hash_ok', fmtN(h.fatti), fmtByte(h.byte)), 'ok'); return 'ok'; }
    const elenco = [t('ver.hash_list'), ...h.differenti.slice(0, 8), ...h.mancanti.slice(0, 8), ...h.errori.slice(0, 8)];
    aggiungiRisultato(t('ver.hash_ko', fmtN(h.differenti.length), fmtN(h.mancanti.length), fmtN(h.errori.length), fmtN(h.totale)), 'errori', elenco);
    return 'differenze';
  }
  return 'no';
}

async function registraCronologia(p, r) {
  try {
    await invoke('cronologia_aggiungi', {
      voce: {
        quando: dataLocale(), profilo: p.nome, modo: p.modo, origine: p.origine, destinazione: p.destinazione,
        codice: r.codice, copiati: r.copiati, byte: r.byte, extra: r.extra, errori: r.errori, durataMs: r.durataMs, log: r.log,
      },
    });
  } catch (e) { /* la cronologia non è essenziale */ }
}

function collegaEsecuzione() {
  $('#b-avvia').onclick = () => lancia(false);
  $('#b-prova').onclick = () => lancia(true);
  $('#b-stop').onclick = async () => {
    st.fermata = true;
    impostaFase('stopping');
    try { await invoke('rc_ferma', { id: st.id }); await invoke('rc_ferma', { id: st.id + 'c' }); await invoke('rc_ferma', { id: st.id + 'v' }); } catch (e) { /* già finita */ }
  };
  $('#b-apri-log').onclick = () => { if (st.ultimoLog) invoke('apri_percorso', { percorso: st.ultimoLog }).catch(mostraErrore); };
}

// ---------------------------------------------------------------- cronologia

async function apriCronologia() {
  const box = $('#cr-elenco');
  box.textContent = '';
  let voci = [];
  try { voci = JSON.parse(await invoke('cronologia_leggi') || '[]'); } catch (e) { voci = []; }
  if (!voci.length) {
    const p = document.createElement('p');
    p.className = 'nota';
    p.textContent = t('cr.empty');
    box.appendChild(p);
  }
  for (const v of voci.slice().reverse()) {
    const riga = document.createElement('div');
    riga.className = 'cr-voce';
    const k = v.errore ? 'grave' : esito({ codice: v.codice, annullato: false });
    const classe = { niente: 'niente', ok: 'ok', attenzione: 'attenzione', errori: 'errori', grave: 'errori' }[k];
    const stato = document.createElement('span');
    stato.className = 'badge ' + classe;
    stato.textContent = k === 'grave' || k === 'errori' ? '✖' : k === 'attenzione' ? '!' : '✔';
    const testo = document.createElement('div');
    testo.className = 'cr-testo';
    const titolo = document.createElement('b');
    titolo.textContent = v.profilo + (v.pianificata ? ' · ' + t('cr.scheduled') : '');
    const sotto = document.createElement('small');
    sotto.textContent = v.errore
      ? v.quando + ' · ' + t('cr.error', errTesto(v.errore))
      : `${v.quando} · ${t('num.files', fmtN(v.copiati))} · ${fmtByte(v.byte)} · ${fmtDurata(v.durataMs)}` + (v.errori ? ' · ' + t('num.errors', fmtN(v.errori)) : '');
    const percorsi = document.createElement('small');
    percorsi.textContent = (v.origine || '') + ' → ' + (v.destinazione || '');
    testo.append(titolo, sotto, percorsi);
    riga.append(stato, testo);
    if (v.log) {
      const b = document.createElement('button');
      b.className = 'piccolo';
      b.textContent = t('cr.log');
      b.onclick = () => invoke('apri_percorso', { percorso: v.log }).catch(mostraErrore);
      riga.appendChild(b);
    }
    box.appendChild(riga);
  }
  $('#cronologia').showModal();
}

// ---------------------------------------------------------------- NAS

let nasCorrente = null; // la connessione aperta nel modulo

function disegnaNas() {
  const ul = $('#nas-elenco');
  ul.textContent = '';
  const nuovo = document.createElement('li');
  nuovo.className = 'nuovo' + (nasCorrente && !dati.connessioni.includes(nasCorrente) ? ' attivo' : '');
  nuovo.textContent = '+ ' + t('nas.new');
  nuovo.onclick = () => apriNas(null);
  ul.appendChild(nuovo);
  for (const c of dati.connessioni) {
    const li = document.createElement('li');
    li.textContent = c.nome || c.server;
    if (c === nasCorrente) li.classList.add('attivo');
    li.onclick = () => apriNas(c);
    ul.appendChild(li);
  }
  if (!dati.connessioni.length) {
    const p = document.createElement('li');
    p.className = 'vuoto-nas';
    p.textContent = t('nas.empty');
    ul.appendChild(p);
  }
}

function apriNas(c) {
  nasCorrente = c || { id: idCasuale(), nome: '', server: '', condivisione: '', utente: '', password: '' };
  $('#nas-nome').value = nasCorrente.nome;
  $('#nas-server').value = nasCorrente.server;
  $('#nas-condivisione').value = nasCorrente.condivisione;
  $('#nas-utente').value = nasCorrente.utente;
  $('#nas-password').value = '';
  $('#nas-nota-password').textContent = nasCorrente.password ? t('nas.password_keep') : '';
  $('#nas-esito').hidden = true;
  $('#nas-elimina').hidden = !dati.connessioni.includes(nasCorrente);
  disegnaNas();
}

function mostraEsitoNas(testo, ok) {
  const e = $('#nas-esito');
  e.hidden = false;
  e.textContent = testo;
  e.className = 'esito-nas ' + (ok ? 'ok' : 'errore');
}

function collegaNas() {
  $('#b-nas').onclick = () => { apriNas(dati.connessioni[0] || null); $('#nas-protocolli').innerHTML = t('nas.protocols_text'); $('#nas').showModal(); };
  $('#nas-chiudi').onclick = () => $('#nas').close();
  $('#nas-prova').onclick = async () => {
    mostraEsitoNas(t('nas.testing'), true);
    try {
      await invoke('prova_connessione', {
        server: $('#nas-server').value, condivisione: $('#nas-condivisione').value, utente: $('#nas-utente').value,
        password: $('#nas-password').value, cifrata: nasCorrente.password || '',
      });
      mostraEsitoNas(t('nas.ok'), true);
    } catch (e) { mostraEsitoNas(errTesto(e), false); }
  };
  $('#nas-elimina').onclick = async () => {
    const ok = await conferma({ titolo: t('confirm.nas_delete_title'), testo: t('confirm.nas_delete_text', nasCorrente.nome || nasCorrente.server), pericolo: true });
    if (!ok) return;
    dati.connessioni = dati.connessioni.filter((c) => c !== nasCorrente);
    await salvaSubito();
    apriNas(dati.connessioni[0] || null);
  };
  $('#nas-form').onsubmit = async (ev) => {
    ev.preventDefault();
    const server = $('#nas-server').value.trim().replace(/^\\+/, '');
    if (!server) { mostraEsitoNas(t('err.rete_host'), false); return; }
    nasCorrente.nome = $('#nas-nome').value.trim() || server;
    nasCorrente.server = server;
    nasCorrente.condivisione = $('#nas-condivisione').value.trim();
    nasCorrente.utente = $('#nas-utente').value.trim();
    const nuova = $('#nas-password').value;
    if (nuova) {
      try { nasCorrente.password = await invoke('cifra_testo', { testo: nuova }); } catch (e) { mostraEsitoNas(errTesto(e), false); return; }
    }
    if (!dati.connessioni.includes(nasCorrente)) dati.connessioni.push(nasCorrente);
    await salvaSubito();
    apriNas(nasCorrente);
    mostraEsitoNas(t('dlg.save') + ' ✔', true);
  };
}

// ---------------------------------------------------------------- impostazioni

function collegaImpostazioni() {
  $('#b-impostazioni').onclick = () => {
    $('#i-lingua').value = dati.impostazioni.lingua;
    $('#i-tema').value = dati.impostazioni.tema;
    $('#i-agg').checked = dati.impostazioni.aggiornamenti !== false;
    $('#i-agg-esito').textContent = '';
    const righe = [
      [t('info.cpu'), sistema.processore || '—'],
      [t('info.logical'), sistema.logici || '—'],
      [t('info.robocopy'), sistema.robocopy ? t('info.robocopy_ok') : t('info.robocopy_no')],
      [t('info.compress'), sistema.compress ? t('info.yes') : t('info.no')],
      [t('info.data'), sistema.cartella || ''],
    ];
    $('#i-info').innerHTML = righe.map(([k, v]) => `<div><span>${esc(k)}</span><b>${esc(v)}</b></div>`).join('');
    $$('.versione-programma').forEach((e) => { e.textContent = sistema.versione || ''; });
    $('#impostazioni').showModal();
  };
  $('#i-chiudi').onclick = () => $('#impostazioni').close();
  $('#i-lingua').onchange = () => { dati.impostazioni.lingua = $('#i-lingua').value; applicaLingua(); salvaPresto(); };
  $('#i-tema').onchange = () => { dati.impostazioni.tema = $('#i-tema').value; applicaTema(); salvaPresto(); };
  $('#i-agg').onchange = () => { dati.impostazioni.aggiornamenti = $('#i-agg').checked; salvaPresto(); };
  $('#i-agg-ora').onclick = () => controllaAggiornamenti(true);
  $('#i-apri-registri').onclick = () => {
    invoke('apri_percorso', { percorso: sistema.registri }).catch(() => mostraErrore('non_trovato'));
  };
  $('#b-cronologia').onclick = apriCronologia;
  $('#cr-chiudi').onclick = () => $('#cronologia').close();
}

// ---------------------------------------------------------------- aggiornamenti

const GIORNO_MS = 24 * 3600 * 1000;

/**
 * Chiede a daticloud.it il numero dell'ultima versione. Da solo: all'avvio, se acceso e se l'ultimo
 * controllo riuscito ha più di un giorno; la versione «saltata» non si ripropone. Con «Controlla ora»
 * sempre, con l'esito scritto nelle impostazioni.
 */
async function controllaAggiornamenti(manuale) {
  const imp = dati.impostazioni;
  if (!manuale && (imp.aggiornamenti === false || Date.now() - (Number(imp.aggControllo) || 0) < GIORNO_MS)) return;
  const esito = $('#i-agg-esito');
  if (manuale) { esito.textContent = t('upd.checking'); $('#i-agg-ora').disabled = true; }
  let r;
  try {
    r = await invoke('aggiornamento_controlla');
  } catch (e) {
    if (manuale) esito.textContent = errTesto(e);
    return;
  } finally {
    $('#i-agg-ora').disabled = false;
  }
  imp.aggControllo = Date.now();
  salvaPresto();
  if (manuale) esito.textContent = r.nuova ? t('upd.available', r.ultima) : t('upd.latest', r.attuale);
  if (r.nuova && (manuale || imp.aggSaltata !== r.ultima)) mostraAggiornamento(r);
}

function mostraAggiornamento(r) {
  const d = $('#aggiorna');
  if (d.open) return;
  $('#agg-testo').textContent = t('upd.text', r.ultima, r.attuale);
  $('#agg-scarica').onclick = () => {
    d.close();
    invoke('apri_sito', { chiave: 'pagina', lingua }).catch(mostraErrore);
  };
  $('#agg-dopo').onclick = () => d.close();
  $('#agg-salta').onclick = () => {
    dati.impostazioni.aggSaltata = r.ultima;
    salvaPresto();
    d.close();
  };
  d.showModal();
}

// ---------------------------------------------------------------- test della destinazione

const MB = 1048576;
const test = { inCorso: false, id: '', totale: 0, righe: new Map(), misure: [], concluso: false };

function etichettaTest(codice, thread, file) {
  if (codice === 'grande1') return t('test.l_grande1');
  if (codice === 'grandi4') return t('test.l_grandi4');
  return t('test.l_piccoli', thread, fmtN(file));
}

function azzeraTest() {
  $('#test-righe').textContent = '';
  test.righe.clear();
  $('#test-conclusione').hidden = true;
  $('#test-conclusione').textContent = '';
  $('#test-usa').hidden = true;
  test.misure = [];
  test.concluso = false;
}

function rigaTest(codice, thread, file) {
  let r = test.righe.get(codice);
  if (!r) {
    const box = document.createElement('div');
    box.className = 'test-riga';
    const nome = document.createElement('span');
    nome.className = 't-nome';
    const stato = document.createElement('span');
    stato.className = 't-stato';
    box.append(nome, stato);
    $('#test-righe').appendChild(box);
    r = { box, nome, stato };
    test.righe.set(codice, r);
  }
  r.nome.textContent = etichettaTest(codice, thread, file);
  return r;
}

function testRiga(m) {
  const mbs = m.byte / MB / m.secondi;
  const fps = m.file / m.secondi;
  const piccoli = m.codice.startsWith('piccoli');
  return piccoli
    ? t('test.r_small', fmtN(Math.round(fps)), mbs.toFixed(1))
    : t('test.r_big', mbs.toFixed(1), m.secondi.toFixed(1));
}

listen('rc-test', (ev) => {
  const e = ev.payload;
  if (!test.inCorso || e.id !== test.id) return;
  if (e.fase === 'preparo') {
    const r = rigaTest('preparo', 0);
    r.nome.textContent = t('test.preparing');
    r.stato.textContent = '';
  } else if (e.fase === 'avvio') {
    const p = test.righe.get('preparo');
    if (p) { p.box.remove(); test.righe.delete('preparo'); }
    test.totale = e.totale;
    rigaTest(e.codice, e.thread, e.file).stato.textContent = t('test.running');
  } else if (e.fase === 'fatto') {
    const m = e.misura;
    rigaTest(m.codice, m.thread, m.file).stato.textContent = testRiga(m);
    test.misure.push(m);
    // finite le prove si mostra subito la conclusione: la pulizia del NAS (cancellare i file uno per uno) può durare
    if (e.indice + 1 === e.totale && !test.concluso) concludiTest(test.misure);
  } else if (e.fase === 'pulizia') {
    // dopo l'ultima prova si cancellano i file di prova: sul NAS è lento come la copia dei file piccoli
    $('#test-stop').hidden = true;
    const r = rigaTest('pulizia', 0, 0);
    r.nome.textContent = t('test.cleaning');
    r.stato.textContent = e.totale ? t('test.cleaning_n', fmtN(e.fatti), fmtN(e.totale)) : '';
  }
});

/** Dai numeri misurati al consiglio: dove sta il limite e quanti thread usare */
function concludiTest(m) {
  const per = (c) => m.find((x) => x.codice === c);
  const mbs = (x) => x.byte / MB / x.secondi;
  const fps = (x) => x.file / x.secondi;
  const righe = [];
  const g = per('grande1'), q = per('grandi4');
  if (g && q) {
    const a = mbs(g), b = mbs(q);
    if (a >= 30) righe.push(t('test.c_big_ok', Math.round(a)));
    else if (b >= a * 1.5) righe.push(t('test.c_big_stream', a.toFixed(1), b.toFixed(1)));
    else righe.push(t('test.c_big_cap', a.toFixed(1), b.toFixed(1)));
  }
  const piccoli = m.filter((x) => x.codice.startsWith('piccoli'));
  let migliore = null;
  const p1 = per('piccoli1');
  if (p1) {
    const ms = Math.max(1, Math.round(1000 / fps(p1)));
    // sotto i 10 ms per file l'attesa non è un problema: niente giudizio
    righe.push(t(ms >= 10 ? 'test.c_small' : 'test.c_small_ok', ms, fmtN(Math.round(fps(p1)))));
    const massimo = Math.max(...piccoli.map(fps));
    migliore = piccoli.filter((x) => fps(x) >= massimo * 0.9).sort((a, b) => a.thread - b.thread)[0];
    if (migliore.thread > 1) righe.push(t('test.c_threads', migliore.thread, fmtN(Math.round(fps(migliore))), fmtN(Math.round(fps(p1)))));
    else righe.push(t('test.c_threads_one'));
    // pochi file al secondo e più thread non aiutano: il limite è nel NAS, non nella rete né nel programma
    if (migliore.thread <= 16 && fps(migliore) < 100) righe.push(t('test.c_nas'));
  }
  test.concluso = true;
  const c = $('#test-conclusione');
  c.hidden = false;
  c.textContent = '';
  for (const r of righe) {
    const p = document.createElement('p');
    p.textContent = r;
    c.appendChild(p);
  }
  const usa = $('#test-usa');
  if (migliore && migliore.thread > 1) {
    usa.hidden = false;
    usa.textContent = t('test.use', migliore.thread);
    usa.onclick = () => {
      corrente.thread = migliore.thread;
      scriviForm(corrente);
      leggiEAggiorna();
      $('#test-dest').close();
    };
  }
}

async function avviaTest() {
  if (test.inCorso || st.inCorso || !corrente) return;
  leggiForm();
  await salvaSubito();
  azzeraTest();
  test.id = 'test' + Date.now();
  test.inCorso = true;
  test.totale = 0;
  $('#test-avvia').hidden = true;
  $('#test-stop').hidden = false;
  $('#test-chiudi').disabled = true;
  try {
    const m = await invoke('rc_test_destinazione', { id: test.id, profilo: JSON.parse(JSON.stringify(corrente)) });
    const pul = test.righe.get('pulizia');
    if (pul) { pul.box.remove(); test.righe.delete('pulizia'); }
    if (test.totale && m.length === test.totale) {
      if (!test.concluso) concludiTest(m);
      const p = document.createElement('p');
      p.textContent = t('test.cleaned');
      $('#test-conclusione').appendChild(p);
    } else {
      const c = $('#test-conclusione');
      c.hidden = false;
      c.textContent = t('test.stopped');
    }
  } catch (e) {
    $('#test-righe').textContent = '';
    test.righe.clear();
    const c = $('#test-conclusione');
    c.hidden = false;
    c.textContent = errTesto(e);
  } finally {
    test.inCorso = false;
    $('#test-avvia').hidden = false;
    $('#test-avvia').textContent = t('test.again');
    $('#test-stop').hidden = true;
    $('#test-chiudi').disabled = false;
  }
}

function collegaTest() {
  $('#b-test').onclick = () => {
    if (st.inCorso || !corrente) return;
    azzeraTest();
    $('#test-avvia').textContent = t('test.start');
    $('#test-dest').showModal();
  };
  $('#test-avvia').onclick = avviaTest;
  $('#test-stop').onclick = () => { invoke('rc_ferma', { id: test.id }).catch(() => {}); };
  $('#test-chiudi').onclick = () => $('#test-dest').close();
  $('#test-dest').addEventListener('cancel', (ev) => { if (test.inCorso) ev.preventDefault(); });
}

// ---------------------------------------------------------------- cancella cartella veloce

const canc = { inCorso: false, id: '', percorso: '', inizio: 0 };

function azzeraCanc() {
  $('#del-stato').textContent = '';
  $('#del-barra').hidden = true;
  $('#del-risultato').hidden = true;
  $('#del-risultato').textContent = '';
  $('#del-conferma-riga').hidden = true;
  $('#del-conferma').checked = false;
  $('#del-cancella').hidden = true;
  $('#del-cancella').disabled = true;
  canc.percorso = '';
}

function impostaBarraCanc(frazione) {
  $('#del-barra').hidden = false;
  $('#del-barra-piena').style.width = Math.max(0, Math.min(1, frazione)) * 100 + '%';
}

listen('rc-cancella', (ev) => {
  const e = ev.payload;
  if (!canc.inCorso || e.id !== canc.id) return;
  if (e.fase === 'conteggio') {
    $('#del-stato').textContent = t('del.counting', fmtN(e.file), fmtN(e.cartelle));
  } else if (e.fase === 'cancello') {
    const trascorso = (Date.now() - canc.inizio) / 1000;
    const parti = [t('del.deleting', fmtN(e.fatti), fmtN(e.totale))];
    if (trascorso > 2 && e.fatti > 0) {
      const veloc = e.fatti / trascorso;
      parti.push(t('del.speed', fmtN(Math.round(veloc))));
      if (e.totale > e.fatti) parti.push(t('num.eta', fmtDurata(((e.totale - e.fatti) / veloc) * 1000)));
    }
    $('#del-stato').textContent = parti.join('  ·  ');
    impostaBarraCanc(e.totale ? e.fatti / e.totale : 0);
  }
});

function bloccaCanc(lavoro) {
  canc.inCorso = lavoro;
  $('#del-conta').disabled = lavoro;
  $('#del-stop').hidden = !lavoro;
  $('#del-chiudi').disabled = lavoro;
  $('#del-percorso').disabled = lavoro;
  $('#del-sfoglia').disabled = lavoro;
  $('#del-profilo').disabled = lavoro;
}

async function contaCanc() {
  const p = $('#del-percorso').value.trim();
  azzeraCanc();
  if (!p) { $('#del-stato').textContent = errTesto('cancella_vuoto'); return; }
  canc.id = 'del' + Date.now();
  bloccaCanc(true);
  $('#del-stato').textContent = t('del.counting', '0', '0');
  try {
    const c = await invoke('rc_cancella_conta', { id: canc.id, percorso: p });
    if (c.annullato) { $('#del-stato').textContent = t('del.count_stopped'); return; }
    canc.percorso = p;
    const extra = c.collegamenti ? t('del.links', fmtN(c.collegamenti)) : '';
    $('#del-stato').textContent = t('del.counted', fmtN(c.file), fmtN(c.cartelle)) + extra;
    $('#del-conferma-testo').textContent = t('del.confirm', p);
    $('#del-conferma-riga').hidden = false;
    $('#del-cancella').hidden = false;
  } catch (e) {
    $('#del-stato').textContent = errTesto(e);
  } finally {
    bloccaCanc(false);
  }
}

async function cancellaCanc() {
  if (canc.inCorso || !canc.percorso || !$('#del-conferma').checked) return;
  const p = canc.percorso;
  $('#del-conferma-riga').hidden = true;
  $('#del-cancella').hidden = true;
  canc.id = 'del' + Date.now();
  canc.inizio = Date.now();
  bloccaCanc(true);
  impostaBarraCanc(0);
  try {
    const r = await invoke('rc_cancella', { id: canc.id, percorso: p });
    $('#del-barra').hidden = true;
    const box = $('#del-risultato');
    box.hidden = false;
    box.className = 'risultato ' + (r.annullato ? 'attenzione' : r.falliti ? 'errori' : 'ok');
    box.textContent = '';
    const riga = document.createElement('div');
    riga.className = 'r-testo';
    riga.textContent = r.annullato
      ? t('del.stopped', fmtN(r.cancellati))
      : t('del.done', fmtN(r.cancellati), fmtDurata(r.secondi * 1000));
    box.appendChild(riga);
    if (r.falliti) {
      const q = document.createElement('div');
      q.className = 'r-riga errori';
      q.textContent = t('del.partial', fmtN(r.falliti));
      box.appendChild(q);
      for (const x of r.esempi.slice(0, 8)) {
        const d = document.createElement('div');
        d.className = 'r-dettaglio';
        d.textContent = x;
        box.appendChild(d);
      }
    }
    $('#del-stato').textContent = '';
  } catch (e) {
    $('#del-barra').hidden = true;
    $('#del-stato').textContent = errTesto(e);
  } finally {
    bloccaCanc(false);
  }
}

function collegaCancella() {
  $('#b-cancella').onclick = () => {
    if (st.inCorso || test.inCorso) return;
    azzeraCanc();
    $('#del-percorso').value = '';
    $('#cancella').showModal();
  };
  // cambiare la cartella annulla il conteggio e la conferma
  $('#del-percorso').addEventListener('input', () => { if (!canc.inCorso) azzeraCanc(); });
  $('#del-sfoglia').onclick = async () => {
    const scelta = await invoke('scegli_cartella', { iniziale: $('#del-percorso').value });
    if (scelta) { $('#del-percorso').value = scelta; azzeraCanc(); }
  };
  $('#del-profilo').onclick = () => {
    if (corrente) { $('#del-percorso').value = corrente.destinazione; azzeraCanc(); }
  };
  $('#del-conta').onclick = contaCanc;
  $('#del-conferma').onchange = () => { $('#del-cancella').disabled = !$('#del-conferma').checked; };
  $('#del-cancella').onclick = cancellaCanc;
  $('#del-stop').onclick = () => { invoke('rc_ferma', { id: canc.id }).catch(() => {}); };
  $('#del-chiudi').onclick = () => $('#cancella').close();
  $('#cancella').addEventListener('cancel', (ev) => { if (canc.inCorso) ev.preventDefault(); });
}

// ---------------------------------------------------------------- avvio

async function avvia() {
  await caricaDati();
  try { sistema = await invoke('info_sistema'); } catch (e) { sistema = {}; }
  applicaTema();
  lingua = sceltaLingua(dati.impostazioni.lingua);
  traduciPagina();
  disegnaGiorni();
  $('#compress-d').textContent = sistema.compress ? t('f.compress_d') : t('f.compress_no');
  collegaModulo();
  collegaEsecuzione();
  collegaNas();
  collegaImpostazioni();
  collegaTest();
  collegaCancella();
  const ultimo = dati.profili.find((p) => p.id === dati.impostazioni.ultimo) || dati.profili[0];
  corrente = ultimo || null;
  if (corrente) scriviForm(corrente);
  disegnaElenco();
  aggiornaAnteprima();
  aggiornaStatoPian();
  aggiornaPulsanti();
  if (!sistema.robocopy) mostraErrore('no_robocopy');
  // qualche secondo dopo l'apertura, per non rallentarla
  setTimeout(() => controllaAggiornamenti(false), 3000);
}

window.addEventListener('DOMContentLoaded', avvia);

// Link delle Informazioni: al Rust va solo il nome dell'indirizzo, gli indirizzi sono scritti lì
document.addEventListener('click', (ev) => {
  const a = ev.target.closest('[data-sito]');
  if (!a) return;
  ev.preventDefault();
  invoke('apri_sito', { chiave: a.dataset.sito, lingua }).catch(() => {});
});
