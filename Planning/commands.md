# gsync CLI - Command Reference Draft (command.txt)

## Inizializzazione e autenticazione

- `gsync init`
  Inizializza il tool al primo avvio: crea la configurazione globale, avvia il selettore interattivo della cartella snapshot in inglese (partendo da `C:\` con default `[NEW FOLDER] C:\gitSnapshots\`), verifica la presenza di Git e controlla l'accesso a GitHub.
  *Nota su token/auth:* per repository remote conviene appoggiarsi a Git Credential Manager o a una chiave SSH già configurata sul PC (evitando di salvare token in chiaro nei file di configurazione); `gsync init` può verificare la connessione e guidarti al login/token se manca.

## Gestione repository

- `gsync list --s [-ux]`
  Stampa la lista delle repository configurate/controllate e i percorsi delle rispettive codebase locali (con commit sincronizzato e ultima sync). Senza flag usa righe semplici; con `-ux` (anche `--ux`) mostra la tabella a riquadri doppi.

- `gsync list --a <path_locale_repo> <link_repo_github> [-ux]`
  Aggiunge una repository locale alla configurazione, verifica o imposta il remote GitHub ed esegue subito un confronto iniziale con la repository remota, includendola per le sincronizzazioni future. Senza flag usa righe semplici; con `-ux` (anche `--ux`) mostra la tabella a riquadri doppi con REMOTE e LOCAL.

- `gsync remove <nome_repo>`
  Rimuove una repository dal controllo di `gsync` senza cancellare i file della codebase locale (lasciando opzionalmente intatti gli snapshot già salvati).

## Modalità snapshot ("nest")

- `gsync nest <nome_repo>`
  Attiva la modalità "nest" per `<nome_repo>`: salva gli snapshot all'interno della cartella stessa della repository (ad esempio in una sottocartella dedicata come `.gsync-snapshots/`, fuori da `.git` per non toccare il database interno di Git) anziché nella cartella globale.
  *(Opzionale: `gsync nest <nome_repo> --global` per riportarla al percorso globale).*

## Sincronizzazione, stato e recovery

- `gsync sync [nome_repo]`
  Esegue la sincronizzazione su tutte le repository o solo su `[nome_repo]`: controlla i nuovi commit su GitHub, crea prima lo snapshot locale e allinea la codebase locale all'ultimo commit remoto. Pensato anche per l'avvio automatico del PC da Task Scheduler.

- `gsync status [nome_repo]`
  Mostra lo stato locale rispetto al remoto (commit locale/salvato vs commit su GitHub, modifiche non committate, ultimo snapshot creato).

- `gsync restore <nome_repo> [snapshot_id]`
  Elenca o ricarica uno snapshot salvato per recuperare un commit o delle modifiche sovrascritte.

- `gsync clean [--older-than <giorni>]`
  Pulisce i vecchi file di snapshot più vecchi della soglia indicata o non più necessari.

## Aggiornamento del tool

- `gsync update [--force]`
  Controlla l'ultima release su GitHub, scarica lo zip Windows, verifica la versione del binario e sostituisce `gsync.exe` in uso. `--force` reinstalla la stessa versione. Config, snapshot e avvio automatico restano invariati.