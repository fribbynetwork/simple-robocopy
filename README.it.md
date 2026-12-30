# Simple Robocopy

**Simple Robocopy** è un'interfaccia gratuita e open source per Robocopy, lo strumento di copia incluso in Windows.
È fatta per chi sposta tanti file su un NAS e trova Esplora risorse troppo lento.

*[Read in English](README.md)*

Robocopy copia più file insieme (`/MT`), salta quelli che ci sono già e riprende un lavoro interrotto, ma si usa dalla
riga di comando, con decine di parametri da ricordare. Ci pensa Simple Robocopy: scegli origine e destinazione, decidi
cosa fare e segui l'avanzamento. Il programma non copia niente da solo, lancia Robocopy per te, e il comando esatto è
sempre a schermo: niente di nascosto.

- **Cartelle** di origine e di destinazione, anche di rete (`\\nas\condivisione\cartella`).
- **Modi**: copia, **sincronizza**, copia senza cartelle vuote, **specchio** (la destinazione diventa uguale
  all'origine, cancellando) e sposta. Specchio e sposta chiedono una conferma esplicita: si cancella per sempre, senza
  Cestino. **Sincronizza** copia nei due versi (due passaggi di Robocopy con `/XO`: prima origine → destinazione, poi
  destinazione → origine) e su entrambi i lati resta l'ultima versione di ogni file, senza cancellare niente: l'ideale
  per tenere allineati due computer.
- **Thread in base al processore**: di serie lo sceglie il programma (verso un NAS quanti i processori logici, fra 8 e
  16; fra dischi locali la metà, fra 4 e 8). Se il NAS risponde lentamente (un collegamento VPN, per esempio) ne usa di
  più: 32 da 4 ms in su, 64 da 15 ms, perché con tempi lunghi servono più file insieme per tenere occupata la rete. Puoi
  sempre scegliere tu da 1 a 128. I thread di Robocopy non sono legati ai core del processore: passano il tempo ad
  aspettare il disco e la rete, quindi se ne possono usare più dei processori (anche 64 su un computer con 16).
- **Parametri** spiegati accanto a ogni casella: tentativi e attesa (Robocopy di serie riprova un milione di volte, qui
  2), `/FFT` per i NAS, `/J` per i file grandi, `/Z` riprendibile, `/COMPRESS` (SMB, solo Windows 11 e Server 2022),
  limite di banda, attributi copiati (dati, permessi NTFS, proprietario), filtri (cartelle e file da escludere, età e
  dimensione, non sovrascrivere i più nuovi), saltare le giunzioni e un campo per altri parametri.
- **Prova a vuoto** (`/L`): elenca cosa farebbe senza copiare niente.
- **Test della destinazione**: scrive nella destinazione file di prova (circa 300 MB, in una cartella temporanea poi
  cancellata) e misura un file grande da solo, quattro file grandi insieme e file piccoli con 1 thread (300 file) e con
  più thread (600 file): quelli scelti dal programma, 64 e 128. Dice dove sta il limite (un solo flusso di rete, l'attesa per ogni file o il NAS) e
  propone quanti thread usare.
- **Conteggio prima di copiare** (facoltativo): permette di mostrare percentuale, velocità e tempo che manca. Con lo
  specchio dice anche quanti file verranno cancellati, prima di chiedere la conferma.
- **Avanzamento in diretta**: file copiati, byte, velocità, errori, file in corso, registro. Pulsante Ferma.
- **Controllo dopo la copia** (facoltativo): *veloce* (rifà l'elenco: tutto deve risultare uguale per dimensione e
  data) oppure **con hash SHA-256** dei file appena copiati.
- **Profili** salvati: ogni copia con le sue cartelle e i suoi parametri.
- **Pianificazione** con l'Utilità di pianificazione di Windows (ogni giorno, settimana, mese o tot ore). La copia
  pianificata gira senza finestra e scrive nella Cronologia.
- **Cancella cartella veloce**: cancella una cartella con tutto il suo contenuto con 32-64 thread insieme. Su un NAS
  è molto più veloce di Esplora risorse (che cancella un file alla volta e per ognuno aspetta la rete) e di
  `robocopy /MIR` (provato: con 128 thread impiega quanto con uno). Prima conta i file e chiede una conferma esplicita;
  non passa dal Cestino. Rifiuta dischi, condivisioni e server interi, le cartelle di sistema, il profilo
  dell'utente e la cartella del programma; i collegamenti (giunzioni e symlink) si tolgono senza seguirli.
- **Collegamenti ai NAS**: utente e password per una condivisione SMB. Il programma la collega prima di copiare. Le
  password sono cifrate con il tuo account di Windows (DPAPI): non si leggono da un altro utente o da un altro
  computer. Se il NAS è già collegato a Windows (anche come unità `Z:`) non serve niente.
- **Cronologia** delle copie fatte e **registro** di Robocopy per ognuna.
- Il comando di Robocopy che si sta per eseguire è sempre visibile e si può copiare.
- Portatile: i dati stanno accanto al programma. Tema chiaro, scuro o automatico. Italiano, inglese, spagnolo, francese, tedesco e olandese.

## Il controllo con hash

Robocopy controlla già che ogni file sia stato scritto, ma non ne confronta il contenuto. Il controllo con hash lo fa:
rilegge **dall'origine e dalla destinazione** ciascun file appena copiato e confronta le impronte SHA-256 (con più file
insieme: il processore non è il limite, lo sono il disco e la rete). Quindi costa quanto rileggere ciò che hai copiato:
su un NAS in gigabit circa 100 MB al secondo, dieci minuti per 60 GB. Si controllano solo i file copiati in quella
copia, non quelli già uguali. Non vale per «Sposta», perché l'origine non c'è più. Il controllo *veloce* invece dura
pochi secondi: rifà l'elenco di Robocopy e verifica che non ci sia più niente da copiare.

## Altri protocolli (SFTP, FTP, NFS, WebDAV)

Robocopy lavora solo con percorsi di Windows: cartelle locali e condivisioni **SMB**, il protocollo standard dei NAS
(Synology, QNAP, TrueNAS, router con disco…). SMB si collega direttamente dal programma. Per gli altri Windows deve
prima vederli come una cartella: **NFS** con «Client per NFS» (Windows Pro e superiori), **WebDAV** come unità di rete
(lento), **SFTP e FTP** non sono possibili con Robocopy senza un programma che li mostri come unità (rclone mount,
SSHFS-Win). Per SSH esiste anche [CmdRack](https://github.com/fribbynetwork/CmdRack), che sincronizza una cartella con una macchina senza SFTP.

## Cose da sapere

- Il limite di banda (`/IPG`) non si può usare con i thread: Robocopy lo rifiuta. Con il limite si copia un file alla
  volta e il programma lo dice.
- `/COMPRESS` esiste solo nel Robocopy di Windows 11 e di Windows Server 2022: altrove la casella è spenta.
- Lo specchio non si può fare sulla radice di un disco o di una condivisione, né con la destinazione dentro l'origine
  (o viceversa).
- La copia pianificata parte solo se hai fatto l'accesso a Windows. Se sposti il programma in un'altra cartella,
  applica di nuovo la pianificazione.
- Chiudere la finestra durante una copia la ferma. Si può rilanciare: Robocopy salta ciò che ha già copiato.
- Robocopy scrive nel registro la riga di un file quando comincia a copiarlo, non quando finisce. Il programma conta
  come finiti tutti tranne gli ultimi (uno per thread): con pochi file enormi la barra avanza a scatti, un file alla
  volta.
- Fermando una copia può restare un file a metà per ogni thread (con la dimensione piena ma la data di adesso). Alla
  copia successiva viene sostituito, perché la data non coincide con quella dell'origine.

## Se il NAS è lento con tanti file piccoli

Se il test della destinazione mostra pochi file al secondo (decine) che non salgono con i thread, mentre i file grandi
vanno bene, il limite è nel NAS. Un caso trovato nella pratica (TrueNAS, ZFS): il dataset aveva `sync=always`, quindi
ogni operazione su un file (creare, scrivere, chiudere) aspetta una scrittura sincrona sul disco di log, circa una decina
per file: con un log da 350 scritture al secondo escono circa 30 file al secondo. `smbd` risultava quasi fermo e in
stato `D` (attesa di disco), i processori del NAS inattivi, la rete vuota. I controlli sono di sola lettura:

```text
zfs list
zfs get sync,acltype,aclmode,atime,compression,xattr POOL/DATASET
zpool iostat -v 2
top
```

`zpool iostat -v 2` durante la copia mostra se le scritture vanno tutte sul disco di log (`logs`). Se `sync` è `always`,
`standard` basta per una cartella di file (i dati scritti negli ultimi secondi possono andare persi in un'interruzione di
corrente, ma ZFS non si rovina): conviene dedicare un dataset ai backup invece di cambiarlo per tutto. `always` serve
per macchine virtuali e database, non per le copie di file.

## Controllo degli aggiornamenti

Una volta al giorno, all'avvio, il programma chiede a `https://www.daticloud.it/checklast/simple-robocopy` il numero
dell'ultima versione: un piccolo file di testo che contiene solo il numero. Non invia dati: il server vede l'indirizzo
IP e, nello User-Agent, nome e versione del programma, come per ogni richiesta a un sito. Se c'è una versione nuova
una finestra propone **Scarica** (apre la pagina del programma su daticloud.it, un indirizzo scritto nel programma e
mai preso dalla risposta), **Più tardi** o **Salta questa versione**. Per aggiornare si mette il nuovo eseguibile al
posto del vecchio: i dati accanto restano. Il controllo si spegne nelle Impostazioni, dove c'è anche **Controlla
ora**. Le copie pianificate non controllano mai.

## Dove stanno i dati

Accanto al programma: `simple-robocopy.json` (profili, collegamenti NAS con le password cifrate, impostazioni),
`cronologia.json`, la cartella `registri\` (un registro per copia, in UTF-16 come li scrive Robocopy) e `EBWebView\`
(il motore web).

`finestra.json` ricorda com'era la finestra: misure, posizione e se era massimizzata. Cancellandolo, il programma si
riapre con le misure di partenza.

## Sistemi

Solo Windows 10 e 11 (Robocopy c'è solo lì). Sviluppato e provato su Windows 10.

## Compilare

Servono [Rust](https://rustup.rs), Node.js e Visual Studio Build Tools con il carico C++.

```bash
npm install
npm run build      # eseguibile portatile in src-tauri/target/release
npm run bundle     # installatore (NSIS)
```

Dopo modifiche ai soli file di `src/` si fa `touch src-tauri/src/main.rs` per rincorporarli.

## Licenza

© 2026 [fribbynetwork](https://www.fribbynetwork.net/). GPL-3.0-or-later: vedi [LICENSE](LICENSE). Robocopy è un programma di Microsoft incluso in Windows: questo programma lo
lancia, non lo contiene.
